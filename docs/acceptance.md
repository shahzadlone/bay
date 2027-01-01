# Bay qualification and acceptance evidence

<a id="verify-bay-with-real-guests"></a>

[Delivery queue](planning/README.md) · [Daily test protocol](planning/daily-agent.md) · [Documentation map](README.md)

**Taking over qualification?** Start with the [operator handoff](#daily-agent-readiness).
No build is approved for personal work or a new model run.

## Development checks outside the frozen kit

### D5 · Extracted name matrix · evaluation only

**Partial, not a promotion.** On Linux `7.3.8-1-cachyos` x86-64 the
same extracted host passed the name controls on case-sensitive tmpfs
and casefold-enabled tmpfs. **Do not infer coverage of a disk-backed
personal project.** The separate Btrfs runs exceeded the 15-second
command deadline during Absorb confirmation and enrollment respectively.
Both outcomes are **unknown**. The fixture's `subprocess.run` deadline
terminated each command and its temporary directory was then cleaned up.
No receipt or post-timeout inventory survived to establish commitment
or safe refusal. This does not establish a controller crash or the cause
of the delay. Do not replay either write. Keep Btrfs on hold; do
not extend the result to ext4, XFS, network or other filesystems.
The [frozen kit](#d6--quiet-host-handoff--evaluation-only) remains separate
and restricted. Nothing here qualifies `73996b78` for arbitrary names.

Source `6f08cbdffd5df583822a03628b97de1d3e299ade`, fresh `git archive`,
empty targets, Rust 1.85.1. The initial guest cache lacked the locked
`caseless` index entry. Started a new extraction, prefetched locked inputs
with `python3 -IB scripts/rust-guest-image.py --fetch`, then ran
`CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=3 make rust-package` in a delegated
scope with 4 GiB memory high, 6 GiB maximum, zero swap and 1,536 tasks.
Package PTYs passed. The [kit verifier](reference/rust.md#build-a-private-preview-kit)
matched all three pins without output and again on extraction to a new
private directory. These are local consistency checks, **not** trusted
distribution or independent rebuild evidence.

| Local artifact | SHA-256 |
|---|---|
| Archive | `84bf942c1dcc1ea2b18d7bbf2c8d65d7986fc8dcb5f59985c11ac5bb3d0e80ff` |
| Extracted host | `397870499d13b82c25a61bdfa52770744e4dc72ef5f6a56ad2f3c8fb387c7f0b` |
| Guest image | `1bddbd133a93011190987d4cd3e8d79a5eb6de5699e03e968a660e8e66a9c56e` |
| [External name runner](../scripts/rust-exchange-names.py) | `c6d7201159c7de7c2afa378e7dbba8bbbff4b803fcbf401040a4949e29db8167` |
| [External cut runner](../scripts/rust-exchange-crash.py) | `cf36c0a4af1cd370de59cfdd3a6dbbb61ae7b86bb3423420c5660478bc75e791` |

The two external runner hashes above refer to `aec6c2e`, not the packaged
source. For new runs use the three files below together.
Set `KIT` to the absolute private extraction **outside** `/tmp`. Run
unprivileged with GDB, `chattr` and a delegated scope. Check the actual
filesystem of the first `TMPDIR`. The second command mounts only in a
private namespace. A 128 MiB ceiling correctly refused a checkpoint at
the reserve warning; the final 4 GiB ceiling keeps the guard intact.

```sh
host=397870499d13b82c25a61bdfa52770744e4dc72ef5f6a56ad2f3c8fb387c7f0b
TMPDIR=/tmp python3 -IBu scripts/rust-exchange-names.py \
  --bay "$KIT/bay" --sha256 "$host" --filesystem sensitive --include-cuts
unshare --map-current-user --keep-caps -m --propagation private sh -eu -c '
  mount -t tmpfs -o size=4g,casefold=utf8-12.1.0 tmpfs /tmp
  export TMPDIR=/tmp
  exec python3 -IBu scripts/rust-exchange-names.py \
    --bay "$1" --sha256 "$2" --filesystem casefold --include-cuts
' sh "$KIT/bay" "$host"
```

- Each mode checked current Apply, Absorb and saved Apply with
  `parser.rs`/`Parser.rs`, `straße.rs`/`STRASSE.rs` and composed/decomposed
  `é.rs`. The folding fixtures proved same-inode lookup. Tests included
  late spelling changes, Merge, deletion, Keep both, multi-file approvals,
  exact transfers and Undo. Rejections preserved both file inventories,
  stage, history index and reconciliation state. On sensitive storage,
  explicitly selecting the exact old destination after a source-only
  rename can still preview a deletion. This is not permission to delete
  through another spelling.
- Four ASCII interruptions per mode covered Apply, Absorb and their
  reversals after the first replacement. Sensitive tmpfs added a distinct
  colliding neighbor; folding tmpfs changed the existing entry's spelling.
  Both refused recovery until the ambiguity was removed and a new review
  requested. The extracted host also passed the
  original release-source `rust-merge.py`, `rust-palette.py` and
  `rust-exchange-crash.py --syscall` (six forward, six Undo and four
  recovery cuts). These were process interruptions, not power loss.
- **Pilot still blocked.** Qualify the deployment filesystem and storage
  latency, repeat local safety and recovery controls for the candidate,
  establish trusted delivery and operator separation, verify independent
  recovery, measure costs and complete the guarded independent six-control
  decision with explicit approval. No model controls were attempted.

#### Offline regression controls on `39787049`

These results apply only to the locally extracted host above. Ran
the following scripts from the clean `6f08cbd` source with
`--bay "$KIT/bay"`, checking the host digest at each stage. No real
account, inference, independent device, rollback nomination or signer.

- `rust-storage.py` passed its guard and synthetic low-space controls,
  including warning changes before confirmation, failed checkpoint
  capture, protection after Apply, and ENOSPC at backup, journal, lock
  and receipt writes. Each ENOSPC case recovered with history intact.
- `rust-settings-crash.py --sha256 "$host"` passed separately with
  `--recovery`, `--broker`, `--rotation` and `--transfer`. This included
  both generations after nine rotation cuts, five broker journal cases
  and stale transfer progress. `rust-routes.py` checked withheld access,
  expiry and redaction using local fixtures, not a subscription.
- `rust-entry-exit.py`, `rust-console.py --stop-review` and
  `rust-stalled.py` passed. Changes to viewers, shells and pending
  handoff invalidated Stop. With 15 stalled viewers plus the writer,
  the reference completed once on the same PTY. This was a shell
  control, not 16 agent sessions.
- `rust-approvals.py` rejected queued launch, Apply, Absorb, Undo and
  Reset confirmations. Fresh transfer and Reset approvals passed.

#### Storage deadlines and evidence retention

One **new**, guarded Btrfs fixture with the same extracted host used a
single file, no agent and no previous review. Init took 761 ms, enrollment
949 ms, Absorb preview 66 ms, confirmation 391 ms, receipt lookup and
Beginning verification about 3 ms each. The receipt was committed and
the two files matched. Sampling the child every 10 ms observed sync
calls during enrollment staging and during confirmation in the transfer,
project and reconciliation directories. This localizes work in the
successful sample, **not** the two earlier stalls. The unchanged guard
passed. No previous write was replayed or deadline extended.

The revised [fixture helper](../scripts/rust_exchange_fixture.py)
removes successful cases only. On failure, keep stderr private. Inspect
the printed directory and `failure.json` before any further operation.
A timeout records the command and deadline with outcome **unknown**.
Inspect the original, Draft, checkpoint index and pending or committed
receipts before deciding what happened. Do not blindly retry a write.
A private tmpfs disappears with its mount namespace: use a persistent
private `TMPDIR` on the filesystem under test when postmortem access
is needed. Discard failed synthetic data only after reconciliation.

On the same extracted host, the updated runners passed both tmpfs modes
and the ordinary syscall cuts. Separate fault controls delayed reporting
after successful enrollment and Absorb: both 15-second timeouts retained
the private workspace and committed bytes, including the Absorb receipt.
Two stalled PTY controls retained five-second timeout metadata. A timeout
alone did not establish the outcome in any control.

| Updated test file | SHA-256 |
|---|---|
| `scripts/rust-exchange-names.py` | `02d3bc33e1da5dc40a7186043087017e4a6093d099f4469516b55f8fee57004f` |
| `scripts/rust-exchange-crash.py` | `107e1de392a21115331ada0799a7a54088db53f6c23f260ac39b07383fa4c115` |
| `scripts/rust_exchange_fixture.py` | `1910e56756c68b1efcf0c5aa2684dc3b8f5dcafff4ed3f5ab4f691a65d89d27b` |

**D5 · Blocked · Two-file disk follow-up.** A new Linux admission for
the proposed Btrfs control verified the extracted `39787049` and
`rust_exchange_fixture.py` pins above. `rust_phase_cost.guarded`
refused before filesystem detection, fixture creation or any Bay command:
host full memory PSI avg10 **2.83%**, required **below 1%**. Available
memory 11,729 MiB, guard lab disk free 7,683 MiB, scope 39 MiB with zero
OOM kills. No timeout, transfer result or failure directory on this
attempt. Neither earlier timeout has a known outcome.

On a quiet host under the unchanged guard (10 GiB delegated scope, no
swap, 2,048 tasks), check the actual persistent private Btrfs destination
and free space separately from the guard's `/tmp` lab. Use the pinned
failure-retaining `fixture` above, new registry and original, 15 seconds
per command. Enroll one stopped exchange Draft from three files. Change
two in the original and edit the third differently on both sides.
Preview Absorb for just the two paths, verify both inventories unchanged,
then confirm that fresh plan once. Require exact selected bytes, both
independent edits, one matching committed receipt, no pending transfer
and verified Beginning. Preserve failures for inspection. Even a pass
does not qualify the full spelling matrix or explain historical stalls.

##### D5 · One-shot quiet-host disk procedure

**Offline harness checks only; deployment remains blocked.** From the
checkout containing this probe, `python3 -IB tests/e2e/test_exchange_disk.py`
passed five controls for admission, preview, metadata, receipt rejection
and retention after a real `sleep` timeout. No Bay invocation or admission
retry. Use a **different quiet operator host** for the following run.
Use the independently checked extracted D5 host above, not the frozen
D6 kit. Set `BTRFS_LAB` to a canonical absolute path on a persistent,
case-sensitive Btrfs test volume, outside projects and registries.
Keep stderr private. No writers or watchers in the lab.

```sh
set -eu
host=397870499d13b82c25a61bdfa52770744e4dc72ef5f6a56ad2f3c8fb387c7f0b
sha256sum -c - <<'PINS'
70ef96a68bfc8a5f8bc4623c7c4ded25b5019bd3256394b4550b333b480a2596  scripts/rust-exchange-disk.py
1910e56756c68b1efcf0c5aa2684dc3b8f5dcafff4ed3f5ab4f691a65d89d27b  scripts/rust_exchange_fixture.py
a7d310cd8207618ebc17fb4f3c0969e7e3672eb82ed28808abb810aa585a5fad  scripts/rust_phase_cost.py
131e77a37ca4e9f661e1adca6b0915bcf8fdbfbb0aa04ea6b06eaa2c25e04c33  tests/e2e/lab.py
PINS
umask 077
parent=$(mktemp -d "${BTRFS_LAB:?}/d5.XXXXXXXX")
printf 'Private D5 parent: %s\n' "$parent" >&2
systemd-run --user --scope -q -p Delegate=yes -p MemoryMax=10G \
  -p MemorySwapMax=0 -p TasksMax=2048 \
  python3 -IBu scripts/rust-exchange-disk.py \
  --bay "${KIT:?}/bay" --sha256 "$host" --parent "$parent"
rmdir "$parent"
```

The selected filesystem needs at least 4,096 MiB available at admission,
before each command and at the final sample, **in addition** to the
existing lab guard. `volume_free_mib` is the minimum successful sample.
The runner creates its own private child. Interpret the final JSON:

- **`blocked` (2):** no Bay command attempted. Check `reason`.
  A refused admission before a later command instead reports `unknown`
  with `admitting` naming the command not started.
- **`unknown` (1):** do not rerun. `TimeoutExpired` during a Bay command
  means the 15-second deadline passed, not that the write failed. Check
  `stage`, `elapsed_ms`, private stderr and the retained child as above.
  No final JSON also means no proof of completion.
- **`verified` (0):** the printed `receipt` matches the only committed
  two-file Absorb, Beginning verified, inventories matched, the final
  guard passed and the child was removed. Archive the result with the
  pins. This is one storage control, not a release approval.

### Development checks by feature

#### Independent TestShield field retest · af14ca89cf · Partial

Linux x86-64 Process Draft, fresh `HOME` and `BAY_HOME`, GitHub revision
`af14ca89cff198d1e00c94ca3dd3bf4e3699d58a`. TestShield built
`cargo build -j 3 --locked --release -p bay-cli --bin bay`:
SHA-256 `6bd38a1416349b76aa4188b80b8aa7ba9b760b3c4383c6969332bebc99986a42`.
Native OMP 19.8.14 `91383cac9bee60ff5c4c8434a4121766828c4b1e2639c5ef4e0a85637c6a725a`,
CPU loopback llama.cpp b13718, Qwen2.5-0.5B Instruct Q4_K_M. Three writers
and one Watch. Amber and Birch shared a synthetic original, Cobalt used
a separate one. No personal registry, project or credentials.

TestShield used a delegated 5 GiB scope with swap disabled, 512 tasks,
300% CPU, CPU weight 20 and I/O weight 25. Admission required available
memory above 7,600 MiB, host full memory PSI avg10 below 0.8%, one-minute
load below 16 and scope usage below 3,900 MiB. Peak 2,372 MiB; no OOM.
Pressure interrupted the long answer and prevented another inference
round. The remaining checks used denied routes and stopped data.

**BAY-11/21 · streaming writer loss.** Sanitized sequence inside the
private lab with the reviewed candidate first on PATH. The operator
provisioned a private model configuration and reviewed loopback grant
before opening the terminal. OMP was invoked with `--no-tools`.

```sh
bay enroll amber --from shared --quiesced --allow-exchange --omp-binary "$OMP" \
  --entry omp --confirm "$ENROLLMENT_REVIEW" -- omp --model inference/qwen \
  --thinking off --no-tools --no-context-files --no-skills --no-rules \
  --no-extensions --system-prompt-template /home/dev/.omp/agent/simple.md
bay open --id amber       # Writer, 100×30
bay open --id amber       # Separate 100×30 PTY: choose Watch
bay terminals --id amber  # Record primary launch
bay open --id amber       # Fresh 100×30 PTY after closing stalled master
```

All PTYs used `TERM=xterm-256color`. On a 384-token route the controller
asked for a numbered list of 250 planets. At 8.431 s after the primary
request, generation was visible and the controller stopped reading only
the writer. At 13.405 s, 4,095 bytes were unread; Watch had received
39,572 additional bytes and 12 primary chunks arrived during the 4.974 s
stall. The controller closed the stalled master without draining it.
The new writer started at 13.562 s and displayed the model label at
13.611 s during the same stream, launch and OMP PID. Escape ended the
stream at 23.254 s. OMP recorded the partial answer as `aborted`.

Simultaneous Watch and rejoin frames matched all rows and visible cursor
`(3, 23)` zero-based in both pyte 0.8.2 and headless xterm.js, without
resizing. Frames also matched after interruption and idle detach/rejoin.
An unsent marker and suffix appeared once, not in the journal. The primary
and two auxiliary title requests all began before client loss; no replay.
A second cold launch made no request before input. All 101 sampled writer
titles identified the Draft; Watch labeled input disabled. **OMP-02 remains
open:** no completed composer prediction. Not a viewer-load qualification.

- **BAY-18/20:** Ten three-way waves per command passed 30/30 complete and
  30/30 selected-point `checkpoint verify` checks with `--include-session`.
  Shared locks allowed verification; exclusive workspace and history locks
  gave distinct retry guidance. Shell-only Stops without a first turn were
  files-only, not counted as session passes. Three denied requests recorded
  `error`; entry verification, saved journal and session-only Restore agreed,
  including Birch at 60×12. An intervening shell command yielded an unknown
  last ending, not evidence of the earlier abort. Not a four-ending rerun.
- **BAY-23:** 18/18 fresh imports across six three-way rounds, one journal
  per reviewed ID and unchanged original selections. Occupied IDs refused
  stale CLI and 60×12 approvals. Inspect and Compare verified the imported
  journal without printing transcripts or changing post-import inventories.
- **BAY-12/19/24:** Private changed-file previews hid contents until requested.
  Among three simultaneous approvals the shared loser got a scoped busy
  hint, no receipt and a fresh conflict; it could not inspect or undo the
  winner's write. One shared write and two separate writes committed, with
  correct singular/plural receipts. Both Undos restored the originals
  byte-for-byte. The 60×12 conversation review kept instructions intact.
- **BAY-25:** At 80×24 both shared Apply reviews split the encrypted-session
  expiry notice mid-word. This is separate from the 60×12 recovery review.

This is independently reported field evidence on the stated revision,
not a frozen kit, a D6 control, independent-host recovery or a release approval.

#### D0–D4 · Extracted offline baseline · Partial

**Local regression only.** Linux `7.3.8-1-cachyos` x86-64. This is a
different build from the name matrix and the frozen handoff. Do not
combine their results. No real account, model, personal registry or
existing Herdr session was used.

| Input or output | Pin |
|---|---|
| Source (including named repository runners) | `b425e5e08c6772fe4e71b0690089fa1103ad50f3` |
| `git archive --format=tar` SHA-256 | `592c53871fa152c9d6a18c4e652a3afcaf9ff7d4b632f0921d1a68380be50bab` |
| `Cargo.lock` SHA-256 | `ad76fc310f2fe017b173e8e03bbf091c98726e3cd5eabf841b1fa24aa64a80dd` |
| Local tar SHA-256 | `ec9b9e669ce885ac81a050384d8605b749553e15d320c55a19becae7c8b21c92` |
| Extracted `bay` SHA-256 | `7ccd271596e0b7681379ac41f04bb5e2f397382fee35e12c62dbeb59764b7246` |
| `shell.tar` SHA-256 | `361ed37d3adea99e25331212ad8f0844d89a2a61ce20340fe6d4b5b7814aa76c` |
| Standalone OMP 19.8.14 | `91383cac9bee60ff5c4c8434a4121766828c4b1e2639c5ef4e0a85637c6a725a` |
| Private Herdr server | `14d9e8bc8b4a9e0118d77c32266f76d461f09b40342eb23752960bd89f59929d` |

**Build boundary.** Extracted the named revision into an empty tree;
compared all 766 regular files and executable bits with the archive.
Started with empty targets, prefetched Cargo and locked Alpine inputs,
Rust 1.85.1, frozen release builds under the build governor (4 GiB high,
6 GiB maximum, no swap, 1,536 tasks). The shared compiler lacked musl
(`E0463`); selecting a compiler path alone did not resolve it. Kept the
GNU host, passed the matching cached Rust 1.85.1 `--sysroot` explicitly
to the guest build and used the [packaging script](../scripts/rust-package.sh)
through tar assembly only. The [verifier](../scripts/rust-verify-kit.py)
matched all three local pins both without extraction and with `--out`
to a fresh private directory. No signer, installation, paired guest boot
or full `make rust-package` smoke: the latter includes exchange work.

**What ran.** From that source, point `--bay` at the extracted `bay`,
not a checkout binary. Each row below used synthetic data, separate
delegated scopes (10 GiB maximum, zero swap, 2,048 tasks), the
[lab guard](../tests/e2e/lab.py) and host digest checks. All twelve
attempted scopes returned inactive: eleven passed, one refused admission.
Temporary orchestration used [`guarded`](../scripts/rust_phase_cost.py)
for runners without their own guard. Named helpers were called in
isolation, not their wider scenarios. PTY checks used pyte 0.8.2 where
required.

| Stage | Control and result |
|---|---|
| D0 | `scripts/rust-workspaces.py --enrollment` passed naming, inventory, cancellation, competing creator, stale inputs and stopped Draft/Live choices. No exchange executed. |
| D0–D1 | `scripts/rust-folder-open.py` passed cold/warm selection, nested paths, explicit UUID, folder movement during signed launch and changed defaults during Later/Adopt. Ambiguous Apply refused. |
| D0 | `rust-palette.py::folder_choice` and `rust-operator.py::defaults` passed filtering, path replacement, old/new signers, wrong second key, transfer hold, concurrent binding and clearing the choice. Disposable Ed25519 keys only. |
| D1 | Isolated `rust-daily.py::refused_launches` rejected invalid policy, missing staged OMP and unavailable user namespaces. A synthetic Off `exec` wrote private home, work and temp. Python could not read external fixtures, including SSH/config/browser, backup, sibling, registry and history, or reach the two tested loopback ports. Checked symlink, changed cwd, filtered environment and stopped status. A shell child attempted write and unlink; host canaries stayed unchanged. Not a nested-agent test. |
| D2 | `scripts/rust-clone.py` passed loopback SHA-1/Balanced and SHA-256/Restricted clones, case and Unicode pairs, stale grant, wrong commit, controller loss, emergency stop, atomic installation and historical recovery. No `--casefold` or debugger cut. |
| D2 | `scripts/rust-cold-git.py` recovered both Live and Draft from full and incremental archives into offline Drafts on this machine. All four preserved Git index, worktree, private home, history and tools. |
| D3 | `scripts/rust-routes.py` passed saved-route selection, operation, expiry, redaction, withheld credential, offline review and stale settings. **Not** proof of a working subscription. |
| D3 | In the D1 lab, `rust-daily.py::route_lifetime` observed 502 on a down endpoint and 200 then 403 across expiry with one upstream hit. A separate working grant succeeded before and after `sibling_denial` with no sibling request upstream. Only synthetic loopback HTTP. |
| D4 | `scripts/rust-stalled.py --omp BIN` drained 42,617 redraw bytes at 100×30, matched the rejoined frame and kept one edited input. `scripts/rust-herdr.py --herdr SERVER --omp BIN --omp-resume` passed abrupt tab loss, unsent input, cold reentry and both encrypted Stop identities. |
| D4 | `scripts/rust-composer.py --omp BIN` at 80×24: standalone and Draft each made two primary, two prediction and three title requests. Mixed-case ghost replaced, exact skip hidden. Disabling predictions in Draft removed only the two prediction requests. Scripted replies, not inference. |

**Refused at admission.** The separate `rust-routes.py --runtime`
scope refused before the runner started: host full memory PSI avg10
1.46%, limit below 1%, 16,301 MiB available, 7,514 MiB lab disk free,
zero scope OOM kills. No retry. Other distinct controls were deferred
at 3.95% and admitted separately after pressure subsided. The lease
probe does not substitute for the runtime listener check.

**Separate W5 control, included in the scope count.** Ran
`scripts/rust-snapshot.py --bay BIN --boot BOOT --kernel KERNEL`
in one disposable networkless Q35 guest. The same extracted CLI kept
Beginning, later editor changes and Draft independent. Frozen writes,
live nesting, omitted subvolume placeholders (including a directly
selected stub) and omitted home were refused; a normal empty folder
passed. This is not a D5 disk run, migration or independent hardware.

| W5 input | SHA-256 |
|---|---|
| QEMU | `30e4df64e659597827b767a67e6442fbab6f76e20040484027c6917b71f8eb08` |
| Kernel | `413f66dd459c2ebf4a5efa4ea546bc101f5faeb2cf33ffd86b9dd27a7643074e` |
| Base initrd | `b8f57ce297ad62a865dfd722ffd4f719b2c31229909275f9442febbaa9efbc39` |
| BIOS | `b7dea28b1ab93d43f427232f5f6ab07c828fd97765d9b1daaf1b1712b39946e2` |
| Snapshot runner | `251eb77570942c5f51d80b14beceeaf9de4a6fdc83ed320e96814f2c64d3784e` |
| Guest drill | `9d49cc51339a97164639801e3bbc10b64cdc64724973b35e87fa3dfdb624d635` |

**Still required:** quiet-host runtime and confinement evidence, real
nested tools and exact conversation continuation, independent recovery,
trusted distribution, controlled costs and operator approval. No D5,
R3, D6 or held trials ran. No promotion or replacement of frozen kits.

#### D2 · First keys, occupied imports and rollback · Partial

Five additional guarded scopes passed on the **same** extracted
`7ccd271596e0` host above. Each ended inactive. Separate local registries,
synthetic data, no original registry shared between versions. No change
to the runtime refusal or the other holds.

- **First conversation key.** `scripts/rust-settings-crash.py --bay BIN
  --sha256 HOST_PIN --recovery` from `b425e5e` passed the interrupted
  first save, empty/partial/conflicting staged keys, a late `key.next`,
  five failed directory syncs and successful retry with the original
  inode and a verified encrypted session. Recovery and export each
  passed unsupported, created, copied, collision and sync cuts, plus
  the custody ancestor check. Not the entire rotation crash suite.
- **Cold transfer.** Used the supplemental
  [handoff drill](../scripts/rust-cold-handoff.py), SHA-256
  `5eb0b51a5fdbd6bb568eb5ef8e3ab006915f194f1d2a87583fe2f0fd13cbda8c`,
  for both `prepare` and `receive --compare-import`. Used `--with-tools`
  and distinct `--harness pi` and `--harness omp` fixtures. Copied
  media and keys separately, removed temporary source copies before
  receiving, and checked the inventory pin. Both verified dirty Git,
  home, ancestry, Beginning, pinned bytes, fresh journal, earlier note
  and current work; OMP also verified the referenced attachment.
  The test tool was `/usr/bin/true`, not a running agent.
- **Occupied ID.** For each adapter, the original confirmation and
  repeat preview refused the **reviewed ID** with the journal alone,
  recovered note alone and both. All twelve refusals preserved home
  inventory and shell entry status. Comparison still matched after
  putting both artifacts back. A separate note-free test below refused
  an orphan note at the proposed ID even without a note in the save.
- **Rollback.** `scripts/rust-rollback.py` from `b425e5e` used previous
  host `2673bf592d6262afc632b333789fa00c7b07a9dea69745cc7741f9e25054b900`
  only as the rollback baseline. Four registry owners. The candidate
  and rollback forks matched the prior inventory and verified the pin.
  Wrong key, substituted archive, stale pin, occupied name and host
  Apply preview refused. The candidate recovered **later** work inertly
  from its separate archive. Not a claim that the older reader accepts
  newer data, or that a production downgrade is approved.
- **Twelve extracted-host assertions.** Compiled `draft.rs` and
  `parallel_readers.rs` from the archive with Rust 1.85.1, its release
  dependencies and `CARGO_BIN_EXE_bay` set to the absolute extraction.
  Each case ran individually with a fresh `IN_OPEN` watch on that
  executable, checking the host digest before and after the set.
  The three-way Pi imports retained the original selections and
  refused replay. Unique test prefixes:

```text
note_free_restore managed_verification_after_live_loss mixed_harness_verification
managed_key_rotation_preserves managed_key_rotation_resumes managed_key_continuity
managed_session_round_trip a_damaged_rolling verified_export_records
compare_export_checks fork_approval_cannot private_imports_share_registry
```

This is one machine and login, not an independent operator, independent
media, a native conversation resume or a D6 qualification.

#### D2 · Folding clone destination · Partial

The [diskless clone control](reference/rust.md#folding-clone-lab)
used the same `7ccd271596e0` extraction, QEMU, kernel, BIOS and base
initrd as the W5 control above. The host `/tmp` still cannot set `+F`.
Instead a separate Q35 boot ran the unmodified `rust-clone.py --bay
/bay --casefold /tmp` as UID 1000 with normal Bubblewrap checks, a
delegated cgroup and a private `casefold=utf8-12.1.0` tmpfs. The guest
had only loopback and ran its own synthetic Git server. No host mount,
shared directory, disk or external service.

Balanced SHA-1 and Restricted SHA-256 both proved inherited folding,
then refused `Readme`/`README`, composed/decomposed `café` and an
omitted empty subtree. Neither spelling collision installed files,
changed history or left staging behind. Ordinary nested names, a newline
and a symlink installed correctly. Both passed controller loss, cold
Stop and extraction of Beginning, checkout and later work. The
Restricted blocked-reply case verified the installed commit offline.
Wrong CLI digest refused before assembly. No debugger cut, host-volume
qualification, D5 exchange, barrier migration or independent machine.

| Supplemental input | SHA-256 |
|---|---|
| [Host runner](../scripts/rust-clone-fold.py) | `f15adec04c657e1d3ac6932d9814abc037bc573393b551f5cdc632c2d35a4bcb` |
| [Guest init](../tests/recovery/clone-fold.sh) | `46393ff78e4ea4e04dd3d1e77679296ab8b6241988eb07106f8ba4b7daa13e80` |
| [Clone drill](../scripts/rust-clone.py) | `007d8604437fe2a243c6dc42e0c00403ff5a9a9a31f8ccbffda72eefd17630de` |
| Boot ROM | `9c49e255340c78fc12e54ed043462bca02fb7fca29b7cfab62ff88a5344b6950` |
| Assembled initrd | `f69781c6f03ce370410b29fce54a38c51f959b90563a65fcfe72635f779b8cd2` |

#### R1/X3 · Group review and recovery · Partial

The [group rehearsal](../scripts/rust-group-recovery.py) ran against
the `7ccd271596e0` extraction on Linux x86-64 in the same guarded scope
configuration as the local baseline. Runner SHA-256
`f9604cb05b58584aef6becc837e2b887426041142767fd78c578f1d78865fec8`;
[host fixture](../scripts/rust-rollback.py)
`7fb860800675a1cd279ad9a9711e9aca612649604a7f876e420aaa1b916c973c`.

- All 23 substitutions refused with no stdout. Both member locks were
  held. Replacing the next or previously inspected member during Create
  or Update preview and confirmation preserved the selection and revision.
- Backup preview, confirmation after encrypted staging and sync, source
  comparison, recovered receipt and recovered comparison also refused a
  link back to the original locked inode. Failed backups left no output
  or temporary archive. Restoring the original directories allowed the
  source to match the kit.
- With the source registry withheld and a full 4 KiB pipe, fork preview
  left the destination parent empty. Confirmation left only the published
  registry. Closing the reader lost the reply. The approved plan and kit
  digest recovered the exact mapping; both project and private-home
  markers and the encrypted comparison matched without a second fork.

This covers stopped synthetic Drafts on one host. It does not establish
a group move, secure erasure, hostile writer resistance or independent
custody.

#### Additional local controls

- **R1 · Partial** — `1d3c6ad3791f`: single and group re-export tests,
  CLI Clippy and Dylint passed. With the registry and keys removed,
  direct-media checks distinguished absent fork records, damaged receipts
  and missing inherited history. Supplying shared parent media resolved
  the missing digest without erasing the inventory warning. No independent
  host or end-to-end lineage claim.

- **W3 · Partial** — `2b8adefe9c84`: two broker units and three stopped
  CLI cases passed with both packages' Clippy and Dylint checks. Expired
  push cleanup kept fetch and unexpired push grants. A model-only review
  could not approve a broader removal even when the matches were identical.
  Saved policy only; no running listener or provider exercised.

- **W1/W2 · Partial** — `3dc9b8e38ea8`: three adoption units and
  13 stopped CLI cases plus Clippy and Dylint passed. Replacing the
  private home with identical managed data invalidated full refresh,
  scoped Absorb and follower approval. Moving that same home to a
  replacement workspace retired a new batch preview. No live activation
  or dedicated filesystem without creation timestamps was tested.

- **W1/W2 · Partial** — `38262ffa220b`: four unit and ten stopped
  integration cases plus Clippy and Dylint passed. Private reports
  refused changed approved settings at the same generation, interrupted
  custody and displaced workspace directories. Approved explanations
  remained readable with stale sockets. No runtime or provider checks.

- **W1/W2 · Partial** — `51c882db899d`: four unit and 14 stopped
  integration cases passed with CLI Clippy and Dylint. Status, refresh,
  scoped Absorb and invalid recovery preserved interrupted captures,
  restore staging and abandoned sockets. The refusal matrix passed
  under both `0077` and `0022` umasks. No cold Open or live controller run.

- **W1/D2 · Partial** — `97d70ec3e8e6`: three adoption units and
  nine stopped profile and recovery cases passed, plus Clippy and Dylint.
  Directory displacement preserved both markers. Changed intent, pending
  transfer and changed settings prevented cleanup or acknowledgment.
  These were deterministic state changes, not power-loss tests.

- **W1/D2 · Partial** — On `6c34bf9` production code, both
  `bay-cli --bin bay` tests under `workspace::adoption::` and CLI
  Clippy and Dylint passed. A committed managed home with the previous
  settings lock refused a conflicting private edit and then recovered
  generation 2 despite broken newer preferences and defaults. One
  Beginning remained. Constructed on-disk boundary, not a process cut.

- **W1/D2 · Partial** — `088203027f91`: profile interruption, settings
  intent and four stopped CLI checks passed with Clippy and Dylint.
  Replaced identical markers, homes and workspace directories retired
  recovery previews. A fresh preview settled a private Draft but could
  not rebind an exchange-enabled Draft. Confirmed stale holds and lost
  replies separately. No dedicated birth-time-less mount or crash run.

- **W1 · Partial** — `ba81a6b26117`: four stopped CLI checks plus
  Clippy and Dylint passed. `config explain --approved` matched saved
  whole and field provenance with invalid local and global TOML,
  including a qualified profile pin and a dotted preset. Interrupted
  operations stayed blocked. No launch or activation evidence.

- **W5/BAY-20 · Partial** — `9dca94139a49`: seven journal and two
  stopped recovery checks passed, plus entry and CLI Clippy and Dylint.
  Explicit inspection counted repeated paths, gaps, deletion and
  recreation, including external deltas. An interrupted synthetic OMP
  branch kept its recorded write through encrypted recovery without
  revealing text or creating the recorded project file. Pi reported no
  OMP counts. No harness run, model or attribution evidence.

- **X1/W1 · Partial** — `34248acc7216`: four policy and four stopped
  CLI checks passed with CLI and peer Clippy and Dylint. Live policy
  review distinguished blocked mixed rules, disabled rows, additions
  and reviewed host replacement/deletion. No remote or runtime claim.

- **W1/X1 · Partial** — `4b391cbe977d`: two peer checks and four
  stopped CLI cases passed. Compared direction ceilings, local-only
  device suppression, changed limits and renamed channels without
  disclosing identifiers in the summary. Verified the host-write warning
  on Live, not Draft, and reversible local file acceptance in each.
  No remote authorization, runtime or release qualification.

- **W3 · Partial** — `2742cb7ae2b4`: one broker, two group and one
  observer test passed, plus broker and CLI Clippy and Dylint. Filtered
  group deadlines distinguished model and Git grants, zero matches,
  malformed policies and stale selections. Unfiltered observer counts
  remained redacted. No credentials resolved or provider calls made.

- **W1 · Partial** — `068374064994`: seven Draft checks and one group check
  plus CLI Clippy and Dylint passed. `config explain --defaults` distinguished
  unrecorded and missing baselines, retained section changes, comment-only edits
  and removal. It withheld damaged baselines and unknown sections, omitted
  private values and left approvals unchanged. No live adoption attempted.

- **X4 · Partial** — Linux `tools/placement`, nightly 2026-08-20,
  `--features vm-lab`: sixteen in-process slot, decision and journal tests
  plus Clippy and Dylint passed. A displaced writer could not acknowledge
  an identical replacement; the replacement remained readable. No child
  interruption or physical-device durability claim.

- **X4 · Partial** — Linux `tools/placement`, nightly 2026-08-20,
  `--features vm-lab`: fifteen in-process journal, decision and slot tests,
  Clippy and Dylint passed. Injected identical-byte replacement and an
  added hard link at the sync boundary each withheld the decoded record.
  No actual power loss, child-kill case or network exchange.

- **X4 · Partial** — Linux `tools/placement`, nightly 2026-08-20,
  `--features vm-lab`: eleven in-process slot and journal tests plus Clippy
  and Dylint passed. An unexpected initial record, missing revocation or
  conflicting saved decision stopped the request without overwriting
  evidence or returning cached grades. Reopening recovered revocation.
  Excludes the child-kill test, VM pair and independently powered workers.

- **W1/W7 · Partial** — `57bc85b82ad8`: four group tests and one list test plus CLI Clippy and Dylint passed. `group defaults` distinguished absent, changed, removed and unrecorded defaults, ignored malformed pending preferences and an unrelated broken lock, preserved results for a held member’s peers and rejected a stale group revision and unreadable defaults. No adoption, live writer or independent-machine test.

- **R1 · Partial** — `838371088509`: three stopped transition/media CLI tests, CLI Clippy and Dylint passed. `migrate verify` and `identify` rejected a byte-identical rollback archive in the original folder and a second key link. Identification succeeded again after unlinking. No rollback execution or independent-host test.

- **R1/W5 · Partial** — `2fc032706107`: eleven stopped CLI cases and CLI Clippy and Dylint passed. Single-project backup, comparison, Reset evidence and mode changes exercised external media. Draft rejected keys, archives and bases under the source or shortcut, a redirected parent, and hard-linked keys and archives. Comparison matched after removing the extra links. No hostile concurrent mount changes or independent recovery exercised.

- **W5/R1 · Partial** — `c8ed6f05ab87`: one ancestry unit and seven stopped CLI checks passed with CLI Clippy and Dylint. A remapped shortcut refused preview, extraction and verification while external recovery succeeded under both 077 and 022 umasks. Includes Live directory loss and retained receipt recovery, not a bind-mount test.

- **R1/X3 · Partial** — `c8b04b5e5feb`: one physical ancestry unit and four stopped group CLI cases passed, plus CLI Clippy and Dylint. Comparison refused a valid archive copied under the shortcut and accepted its external original. Backup refused unsafe paths and a changed key. Alternate ancestor spellings were synthetic, not real mount or independent-host evidence.

- **R3/W4 · Partial** — `609b79c8a2c3`: five entry units and five stopped CLI checks passed, plus entry and CLI Clippy and Dylint. Synthetic OMP and Pi records distinguished idle first turns, lost or duplicate journals, symlink aliases, unfinished appends, unsupported versions and retirement. Group readiness withheld the guest ID and distinguished a missing journal from an unavailable image. No guest boot, live conversation or Stop cut exercised.

- **W1 · Partial** — `467d8c420d69`: two units and three stopped CLI tests, Clippy and Dylint passed on a host with anonymous staging available on tmpfs. No visible plaintext stage at the displacement cut; an occupied revision survived. Inventory and lost-reply checks passed. No unsupported-mount or power-loss qualification.

- **W1 · Partial** — `c58c25066996`: two storage/selection units and three stopped CLI tests passed, plus CLI Clippy and Dylint. `bay registry defaults` distinguished an empty registry, missing workspace storage, a busy registry, two references to one verified copy, no retained copy, damage, unexpected names and unreadable settings. No private text in the report. This samples registered locks, not offline dependencies or deletion eligibility.

- **W2 · Partial** — `2a0c7e45e231`: eight profile units, one settings-intent unit and three stopped CLI tests passed, plus Clippy and Dylint for profiles and CLI. The final seed plan refused newly occupied or vacated destinations and equal-count swaps before recording intent. An approved all-skipped plan preserved private files and did not recreate a later deletion. Not a concurrent writer or power-loss trial.

- **D0/D5/X1 · Partial** — `e4ab6b075f74`: ten offline checks passed, plus Clippy and Dylint for CLI, reconciliation and peers. Enrollment and migration flagged agent directories and instructions without printing private text. Apply and Absorb required exact file selection; peer acceptance rejected old warning-free approvals and preserved previously committed imports. No harness or live service launched. Use fresh v9 enrollment reviews.

- **W1/W2 · Partial** — `56a674898267`: two storage units and four stopped CLI cases passed, plus CLI Clippy and Dylint. Retaining defaults refused a displaced directory and occupied revision. Lost confirmation output distinguished a committed copy from a failed preview; the approved digest remained inspectable after removing the global file. Includes registry initialization and reused-marker repair, not a power-cut test.

- **W1/W2 · Partial** — `ccfd3d14544a`: one intent-publication unit and nine stopped adoption cases, CLI Clippy and Dylint passed. Changed defaults, local preferences, active generation and transfer holds blocked publication before any `updating` marker; restoring the approved inputs allowed commit. Includes signed followers, individual retained revisions and interrupted recovery, not a live operator session.

- **W1 · Partial** — `25bb90661f28`: four stopped list cases, CLI Clippy and Dylint passed. Defaults review distinguished absent, unrecorded, changed and removed revisions, including comments and readable invalid TOML. A dangling global link suppressed output; a damaged lock preserved other rows with a nonzero exit. No preferences were adopted.

- **R1 · Partial** — `67ac62aa0530`: two offline packing-list tests passed for standalone and group full archives, plus CLI Clippy and Dylint. With the registry hidden, `--membership-only` checked the current archive without parent media and rejected mixed scopes, wrong keys and independently repinned changes to group identity, revision, count or same-size UUID membership. No lineage or independent-machine claim.

- **W3/W7 · Partial** — `a7ed7cf2f0d1`: one stopped-guard unit and six offline CLI/adapter cases passed, plus CLI Clippy and Dylint. The guard rejected late directory, endpoint and custody changes. A displaced requirements reader stayed stale after the original returned; a separate reader continued. Displacement was injected between pipe requests, not during a failed sample. No active service probe.

- **W2/W7 · Partial** — `4b1ea64a2365`: five unit and seven stopped CLI/adapter cases passed, plus Clippy and Dylint for `bay-sandbox` and `bay-cli`. Replacing a shared executable between references withheld verification for both consumers and removed both logical and unique byte credits. No executable was launched; this is a sequential observation, not admission.

- **D0/W1 · Partial** — `c7e1313bb87c`: one publication test rejected added, removed or comment-edited defaults and a changed owner without publishing a UUID or marker, then succeeded after restoration. Seven stopped enrollment regressions, CLI Clippy and Dylint passed. The publication test injects changes at the callback boundary, not during a timed copy. No fresh pilot.

- **W3 · Partial — selected grant deadlines.** Linux debug
  `960a4a74a38e`: six group cases and one adapter case passed.
  Covered 0, 900 and 86400 seconds, refused 86401 and stale selection,
  checked inclusive cutoffs, optional grants, private output and
  partial results with a damaged policy. No credential, provider call
  or running supervisor was used. Not a grant eligibility check.

- **R1/W2 · Partial — private repair exclusions.** Linux debug
  `bf0fb6054b76`: three profile and five CLI checks passed. Full,
  incremental and group previews counted a preserved private edit.
  An invalid recovery entry invalidated the group approval; fresh
  review allowed rescue without changing the damaged entry or edit.
  Full extraction contained neither private copies nor lookup records.
  This does not back up or authenticate the excluded edits.

- **X3/W7 · Partial — pending writer changes.** Linux debug
  `839653a1d9da`: four units, four CLI tests and one adapter case passed.
  Pending settings and migration markers on selected, overlapping and
  unrelated registrations withheld both writer reports without naming
  other Bays. Verified replacement stamps and successful reader reuse
  after clearing the fixture. Not an exclusive writer fence or a move.

- **W2/W7 · Partial — selected tool custody.** Linux debug
  `100ce0021621`: three units and seven stopped CLI/adapter tests
  passed. Unresolved controller endpoints blocked tool inspection
  without cleanup. Checked the dashboard panel output directly, not
  a live terminal. Displaced directory guards and zero-reference cache
  accounting were tested separately, not with a concurrent mount swap.

- **W2/W7 · Partial — group managed copies.** Linux debug
  `e9be02f87728`: five units and six stopped CLI tests passed.
  Checked selected versus unrelated private copies with the published
  source file removed, missing files, unresolved links, controller
  debris, stale membership and displaced directory guards. Partial
  reports retained the other member without exposing profile names
  or file contents. No live home or automatic adoption tested.

- **W7/R1 · Partial — group member identity.** Linux debug
  `b3bed064c8f3`: three unit checks, eight stopped group cases and
  four adapter cases passed. Replacing the selected directory during
  observation withheld both readiness and export evidence. This checks
  the locked directory at both ends of one read, not simultaneous group
  consistency or a transient replacement reversed before return.

- **R2/D2 · Partial — promoted destination custody.** Linux debug
  `e8e8fb5d5ce9`: three unit and three stopped CLI checks passed.
  An exclusive workspace lock, busy history, dangling controller
  endpoints and transfer markers blocked promotion receipt repair.
  Unresolved endpoints and transfers also blocked discard preview
  and confirmation. Removing synthetic obstructions allowed repair
  without losing later edits. No live controller was started.

- **D0/R2 · Partial — repairing an existing marker.** Linux debug
  `aa2060cc3db0`: six unit and four stopped CLI tests passed. An
  unsyncable registry descriptor refused an existing registration;
  a valid retry preserved marker contents. Moving the registry left
  the replacement untouched. Verified Trial receipt repair, discard,
  group recovery and lost reply lookup. Not a power-loss test.

- **R2/D0 · Partial — Trial promotion.** Linux debug `8f78560cb149`:
  three units and three stopped CLI checks passed. Expired wall and
  boot deadlines at the publication callback left staging intact and
  no workspace or registration. Replacing the registration parent
  invalidated approval; restoring it allowed promotion and original
  receipt repair. These were controlled clock inputs, not real suspend
  or power loss. Use fresh previews for unpublished promotions.

- **R1 · Partial — whole-group preview.** Linux debug `d4703e91aa93`:
  four group recovery units and three offline CLI tests passed.
  The final check rejected a replaced parent, an occupied registry
  destination and a byte-identical replacement key. Verified group
  publication after source loss, selected-member recovery and lost
  reply lookup in disposable registries. Obtain new approval after
  upgrade. No independent machine or power-loss evidence.

- **R1/D0 · Partial — recovery destination.** Linux debug `e4cce2c51d74`:
  eight stopped CLI checks passed. Single-workspace Fork and Kit Restore
  both refused a changed registration parent without installing a workspace.
  Returning to the reviewed storage allowed recovery. Aligned enrollment,
  Live-to-Draft, paired and configuration-only recovery passed locally.
  Preview again for v2 approvals; no independent machine qualification.

- **D0 · Partial — enrollment storage handoff.** Linux debug `0efd25d2dcac`:
  four store and ten stopped CLI checks passed. Replace the registry
  while moving its children intact, remove or replace `registrations`,
  or replace the workspace store: a v8 enrollment review was refused.
  Adding an unrelated sibling in stable storage still allowed creation.
  A cut at publication wrote the UUID only under the held registration
  parent and returned a published-but-unverified error. Sync errors,
  lost output, backup fork and settings recovery exercised separately.
  No competing first-use PTY or power-loss claim; re-preview old tokens.

- **D0 · Partial — source privacy warning.** Linux debug `13c7fb226be4`:
  seven stopped enrollment tests passed. Draft, exchange and Live dry
  runs warned even with no name matches. Mixed-case agent login, key
  and vault fixtures were flagged without printing contents. Nested
  paths remained escaped and limited to eight private hints; replaced
  roots invalidated approval. This is not content scanning or exclusion.

- **W2 · Partial — source grant inventory.** Linux debug `ebf2d4aabbfb`:
  eight catalog and seven stopped CLI checks passed. `profile tracking`
  distinguished legacy and current grants, an absent head, malformed file
  and tree selections and withdrawn access. Removing the source did not
  change the grant report. This is not proof that Watch can read it.

- **W2 · Partial — independent Untrack.** Linux debug `e917a770c244`:
  eight profile checks and seven stopped CLI checks passed. Withdrawal
  succeeded across missing and corrupted heads. A reconstructed head
  did not restore new tracking authority, even with a missing or null
  grant. The tree reservation still excluded sealed inputs. Legacy
  bindings need fresh tracking to gain this reconstruction check.

- **W1/W2 · Partial — tracking permission cycles.** Linux debug
  `300d19ef9dbb`: eight catalog and seven stopped CLI checks passed.
  Rebinding the same source rejected old Track, Update, Untrack and
  single-file Absorb confirmations. Reconstructing a lost channel head
  with the same digest did not revive Track. Legacy local tree tracking,
  signed release checks and group adoption passed. Older controllers
  cannot read newly created or upgraded local heads. No mixed-controller
  rollback or live adoption qualification.

- **W4 · Partial — same-tick library changes.** Linux debug `2c242896fe6c`:
  seven inventory/refresh checks and six stopped CLI checks passed.
  The fixture equalized directory stamps after changing entries in
  `projects`, `workspaces` and `registrations`. Both repeated Linux watch
  checks and the no-watch comparison rejected stale observations.
  No live terminal or remote filesystem qualification.

- **D0/W1 · Partial — selection during registration changes.** Linux
  debug `176a7b901640`: one mutation check under an existing exclusive
  lease and seven stopped CLI checks passed. Timestamp checks alone
  missed a removed marker in the first drill. Comparing the actual names
  caught it, new members and replacement storage while retaining exact
  UUID recovery. No workload or live terminal launch.

- **D0 · Partial — registry backfill.** Linux debug `4d6fc7aa5ad3`:
  one publication test and six stopped CLI tests passed. Backfill rejected
  changed parent directories despite unchanged UUIDs, preserved both
  empty and populated concurrent registration directories, and reported
  lost confirmation output. No power-loss or independent-host trial.

- **W4 · Partial — Git refresh after registry replacement.** Linux debug
  `91e6f4e32b54`: six library and refresh checks and three stopped CLI
  checks passed. Deferred samples and deferred inventories refused a
  replacement registry; a clean cached result survived an unchanged
  refresh but not a replacement with the same owner. No live PTY run.

- **W1/R3 · Partial — visible original-folder aliases.** Linux debug
  `d8736371574a`: two graph tests and eight stopped CLI/adapter tests
  covered both Live enrollment orders, Draft warnings, sibling independence,
  redaction, indirect writers and displaced roots. The alias test used real
  directory identities with synthetic alternate spelling, including absent
  and linked descendants. No mount was created. Hidden ancestors, external
  writers and exclusive Move remain unqualified.

- **W1/W4 · Partial · Linux debug `eab9b91016cb`.** Four inventory
  and refresh checks and six stopped CLI checks passed. Changing the
  registry or replacing a project, workspace or registration directory
  invalidated the scan. Legacy-only JSON matched the original field
  order; mixed lists preserved the legacy row. No live PTY check.

- **W1/D2 · Partial · Linux debug `182eb6c5a7c4`.** Five stopped
  selection and registration checks passed. After the calling directory
  was removed, explicit Plan by name and UUID and checkpoint listing by
  name reached the expected Draft. Unspecific and unknown selections
  failed. No workspace was launched.

- **D0/W1 · Partial · Linux debug `4d29de5ada65`.** Seven stopped
  CLI checks passed. Older registries distinguished absent storage from
  a dangling link. Four leftover endpoint types blocked registration
  even with prior confirmation. A stalled registration receipt permitted
  simultaneous registry locking and private file inspection. No live
  controller or physical mount loss was exercised.

- **W4/W7 · Partial · Linux debug `824d7dfead42`.** Five local status
  and policy tests passed. List, Plan, Status and compact status failed
  cleanly on `/dev/full` without a panic, UUID or private name in errors.
  Subsequent JSON reads succeeded. No live presenter was exercised.

- **W2 · Partial · Linux debug `f138e4af964e`.** Three stopped CLI
  tests passed. Each dangling controller, broker, batch or batch metrics
  endpoint blocked managed-file status, preview and previously approved
  repair. The endpoint and private edits remained untouched. The shared
  gate was not re-exercised in an interactive terminal.

- **W1/W2 · Partial · Linux debug `24638400ea38`.** Two profile tests
  and three stopped CLI tests passed. `list --managed-review` ignored
  a newer channel and seed edits, identified four private conflicts and
  one unreadable destination, omitted a clean sibling and kept the
  results when the sibling went on transfer hold. No launch or repair
  was needed for the inventory.

- **X2 · Partial · Linux debug `9f4d3919559b`.** Seven journal and
  stopped CLI checks passed. Text, JSON and paged reads to `/dev/full`
  failed without panic or workspace UUID in diagnostics. Reading again
  returned the same cursor. No remote projection was needed.

- **X2 · Partial · Linux debug `ccc7ba0368de`.** Five signed journal
  checks and two stopped CLI checks passed. `query --latest-sample`
  retained the selected event rather than merging later fields, refused
  missing freshness evidence and a corrupted tail, and rejected mixed
  page selectors. No private DefraDB service was started for this check.

- **W3 · Partial · Linux debug `72972fde2654`.** Six scoped checks
  passed. Exclusive registry changes withheld account, route, boot and
  deadline results. Replacement storage invalidated the shared inventory
  despite identical workspace names. Stopped grant and profile reports
  retained their partial-result behavior. No live broker or provider test.

- **D2/W5 · Partial · Linux debug `6133b3ca7357`.** Six stopped
  extraction checks passed. Destination-bound confirmation rejected
  a replaced parent, different leaf or side, a reset Beginning, conflicting
  flags and an occupied path. A fresh inherited paired confirmation
  recovered distinct host and workspace bytes. No physical disk loss test.

- **D2/W5 · Partial · Linux debug `85cb2c18a09e`.** Four publication
  checks and six stopped extraction cases passed, including paired fork
  recovery, missing Live source, Reset and retired receipts. Replaced
  output, displaced or newly public parent and failed directory sync
  reported uncertainty without removing files. The two finalization
  tests also passed with umask `022`. No power-loss claim.

- **W2 · Partial · Linux debug `13afa7025fea`.** Five checks passed.
  A bare profile digest shared across channels remained ambiguous after
  one head advanced. A qualified source staged a cross-channel review;
  a destination-local rollback kept its prior selection rule. Neither
  review changed the active release. No live adoption was tested.

- **W1/W2 · Partial · Linux debug `140d1ed59475`.** Nine checks
  passed across settings, scoped adoption, signed followers, observations
  and private reports. The same channel requested by two aliases refused
  review; two distinct channels with identical digests remained valid.
  Fixed selections of 128 passed and 129 failed before catalog access.
  No running configuration was replaced.

- **W1/W2 · Partial · Linux debug `673b07211686`.** Four stopped
  checks passed. `list --profile-review` preserved known changes alongside
  an unavailable head, distinguished invalid approvals from empty results,
  and reported every unreadable registration beyond the desktop row limit.
  The desktop snapshot still refused the oversized inventory. No active
  settings change or desktop delivery was exercised.

- **W2 · Partial · Linux debug `03c6e905872f`.** Five scoped checks
  passed for desktop profile counts, group and per-Bay review, and
  notification priority. One Bay with both a changed and a missing head
  contributed to both counts. A busy catalog left fixed pins unaffected.
  No desktop bus delivery or active workspace was tested.

- **W1/W2 · Partial · Linux debug `861f09c9523e`.** Eight scoped
  checks passed. `group profiles` distinguished old and current approvals
  of one channel and a fixed pin. A busy catalog or unsettled member
  preserved other results and returned nonzero. Stale membership was
  rejected before reading the replacement. No live adoption or PTY trial.

- **W2/W7 · Partial · Linux debug `0540621affdb`.** Nine scoped
  checks covered `profile_updates_v1`, private CLI parity, the 128-profile
  limit, stale generation, busy catalogs and workspace locks, unsettled
  custody and denied operations. The host pipe returned counts without
  channel names, revisions or paths. No external display was launched.

- **W1/W2 · Partial · Linux debug `a53f16e78d0b`.** One stale-selection
  and four stopped profile checks passed. `profile status --updates`
  distinguished fixed, current, changed and busy heads even with identical
  digests or broken local preferences. No signed observation was created
  by the private report. This did not exercise live profile adoption.

- **W1/W4 · Partial · Linux debug `9b5911ba585d`.** Three unit
  and six stopped CLI tests passed. Replacing the approved policy while
  retaining name and generation withheld stale text and JSON. Pending
  preferences remained visible. Next open was reviewed statically;
  no live terminal or VM start.

- **W4/W7 · Partial · Linux debug `313552dd5086`.** Two scoped
  observation tests and four stopped CLI checks covered late transfer,
  abandoned endpoint and VM custody markers, registry changes and
  desktop privacy. No active supervisor or external client was exercised.

- **D4 · Partial · Linux debug `45c8fcfb7115`.** A filter test and
  four stopped controls exercised blocked Live and guest labels, desktop
  snapshot privacy, custody disagreement and alert counts. `Root blocked`
  preserves the stopped phase. No live display or PTY qualification.

- **R1 · Partial · Linux debug `96f73950c22c`.** A stopped copy
  with stdout directed to `/dev/full` retained a pinned inspection
  command on stderr. Replaying it after the first lost reply, publication
  or cancellation copied zero bytes. Two scoped journal tests also passed.
  This does not cover loss of both streams or independent recovery.

- **D0/D5 · Partial · Linux debug `d0dda8c17c8b`.** Five stopped
  controls passed. A legacy Live root under `.git` reported the block
  for automatic and manual startup. Git and WIP sampling, preset directory
  and combined checks refused. Receipt inspection, saved extraction
  and verified export remained available. The interactive preset picker
  was reviewed statically, not exercised in a live terminal.

- **R1/W7 · Partial · Linux debug `a368a7648747`.** Scoped CLI and
  adapter checks matched the same journal ID, refused replacement
  before inspection, preview, repair, cancellation or publication,
  and preserved the original ID through staging and publication.
  These checks do not establish independent media or custody.

- **R1/W7 · Partial · Linux debug `8465b06a1e45`.** Four stopped
  adapter, 30 transfer and three client tests passed. Read-only
  progress and repair clients negotiated `transfer_journal_v1` and
  matched the writer's journal. Both rejected an unbound read, a
  different copy with identical ID and offset, and replacement after
  binding. No new write permission, network or custody qualification.

- **D0/R1 · Partial · Linux debug `13f086d0c22d`.** 22 scoped offline
  controls passed for registry initialization, group recovery, private
  imports and transfer storage. New registries and import directories
  refused `.git` destinations. Late parent or prepared registry changes
  prevented publication; lost replies and source-free recovery retained
  the expected identities. VM coverage used a synthetic legacy archive,
  not a running VM. Independent-device and release gates remain open.

- **D5/X1 · Partial · Linux debug `0ef0b074f527`.** 26 local peer
  consent and change tests, 29 history lifecycle and restore tests
  and two stopped file-transfer CLI tests passed. An older Live
  recipient rooted at `.GiT` refused new acceptance before retention.
  A staged config edit during consent kept the original unchanged;
  unchanged Live and Draft transfers retained reversible receipts.
  No concurrent-writer guarantee, network trial or release credit.

- **D0/D5 · Partial · Linux debug `133cae162d4e`.** 49 scoped offline
  checks passed across enrollment, extraction, exchange and recovery.
  Operator handoff: use a fresh enrollment preview and keep `.git` and
  its descendants out of source, binding and extraction paths. An
  ordinary worktree containing `.git` still enrolled and extracted;
  a synthetic older Live registration under `.git` retained history
  verification, private extraction and verified backup. Replacing the
  source, independent shortcut, extraction parent or host between file
  installs invalidated the affected operation. No detection of bare or
  arbitrarily named external Git directories. No startup, field, frozen
  kit or release claim.

- **D5/W5 · Partial — Live Git recovery restriction.** Linux debug
  `1f5b5de8e216`, 20 history and nine stopped CLI tests. Whole Restore,
  combined conversation recovery and Undo refused Git administration
  changes. Covered stale review, older Undo preimages, altered staging,
  nested and case-varied roots, `.git` indirection, hard links and adding
  or removing a repository. Private extraction, ordinary selected files
  and unchanged-metadata Restore and Undo succeeded. **Operator handoff:**
  a changed Git index alone can block full Live recovery. Use
  [private extraction or an ordinary path](reference/rust.md#live-mode--original-workspace);
  no host Git trust override. No interactive or frozen-kit credit.

- **X1/W7 · Partial — local pause evidence.** Linux debug `d81c03aa4b5f`,
  one stopped adapter, one client and seven local peer tests. The reader
  distinguished no pause, absent journal and verified retirement. Busy,
  damaged, wrong-owner, changed generation and expired observations
  did not establish retirement. No remote deletion or live-run claim.

- **W7 · Partial — journal-bound reconnect.** Linux debug `96e282606ad2`,
  30 transfer, two protocol and four adapter tests. Same owner, source,
  UUID, offset and delegation in two directories: the wrong journal
  was refused. Replacement at the same destination blocked inspection
  and writes. The right journal stayed identifiable from staging through
  publication. This checks local continuity, not remote custody.

- **W7 · Partial — delegated copy settings.** Linux debug `518d5f750050`.
  Three stopped pipe, two client and one transfer test distinguished
  missing and changed resume pins at the same verified offset with
  identical limits, including separate staging and publication modes.
  No change to progress or limits replies. Settings alone do not identify
  a journal or prove completion.

- **W6/R1 · Partial — host Undo stays local.** Linux debug `360e155bdbfe`,
  14 stopped CLI and four transfer cases. A synthetic Apply changed
  the original and produced an inspectable receipt and Undo preview.
  After the source registry and folder disappeared, a fresh fork
  recovered the changed file and verified both inherited checkpoints,
  without the original journal, receipt lookup or host Undo. Full,
  incremental and group notices distinguish these exclusions from
  checkpoint recovery. No separate-machine or device-loss qualification.

- **W5/R1 · Partial — backup-bound Reset.** Linux debug `460b6f535123`,
  six stopped CLI cases. Stopped Live and Draft
  refused missing, substituted or stale full archives, changed files and
  approval downgrade. Guarded Reset with an explicit session used a
  separate archive key and verified the new encrypted Beginning.
  No interactive or independent restore qualification.

- **W5 · Partial — inherited history cost.** Linux debug `ff3537454f3c`,
  five history cases and three stopped CLI cases. Compared the source and
  recovered pinned floor, Undo-only bytes and receipts separately from
  local allocation. A missing parent, writer, pending capture or Restore
  stage prevented inherited accounting without mutating the history.

- **R1 · Partial — direct archive links.** Linux debug `5fff5fece1c8`,
  two transfer units and five stopped commands/tests, including
  single-workspace recovery with both source registries offline.
  Independently pinned group
  lists and encrypted archives with different keys verified two child
  links to one parent with an additional member. Refused a wrong source
  UUID, stale parent revision, changed media, partial arguments and wrong
  keys. No transitive lineage or ownership verdict.

- **W3/R1 · Partial — standalone sealed media.** Linux debug `c40f5381d566`,
  five native age cases. Stopped offline verification
  after changing registries used disposable native age identities. Missing
  pins, wrong binding, modified ciphertext, validation and replay were
  refused. The destination retained no installed input.

- **R1 · Partial — direct media packing lists.** Linux debug `a6f4e005ca3f`,
  five stopped CLI cases. Checks
  compare a second-generation single fork and a mixed group, including
  two members sharing one previous archive, absent and damaged lineage
  records, wrong or duplicate media, changed pins and keyless verification
  with the registry offline. No assertion of transitive completeness.

- **R1 · Partial — second generation.** Linux debug `5f63fde1e64e`,
  six stopped CLI cases. The recorded original media pin remained
  available after ancestry loss. Full, incremental and group
  previews reported the excluded pinned ancestor. Broken receipt
  invalidated group approval. An empty registry recovered the child's
  two local points only. This is not independent-operator qualification.

- **W1 · Partial — historical follower discovery.** Linux debug `ebf149e3db39`,
  six stopped CLI cases. A proposed unrelated follower was excluded. A scoped review
  remained discoverable after the source defaults file disappeared or
  proposed a fixed pin. Damaged retained bytes suppressed the suggestion
  without preventing inspection of the new preferences.

- **W3 · Partial — required operation changes.** Linux debug `8af48abd1192`,
  six stopped CLI cases. Offline review distinguished
  unchanged fetch, a locally cleared list and switching fetch to push on
  the same route. No grant or provider check was requested.

- **W1/X1 · Partial — private defaults approval.** Linux debug
  `92be3f63e19d`, three stopped CLI cases and one unit. A workspace Settings
  key invalidated an unsigned plan. A noninteractive confirmation and
  a signed plan after key removal both refused without retaining data.
  No live signing terminal exercised here.

- **W1 · Partial — retained defaults.** Linux debug `54c604dd7ae7`,
  eight stopped CLI cases and two units. Reviewed private defaults
  survived source deletion and later replacement for single-profile
  adoption and checkpoint timer inheritance. Changed input, repeated
  confirmation and damaged retained bytes were refused. The receipt
  omitted global file contents.

- **W1/W2 · Partial — signed enrollment.** Linux debug `5c376e527bca`,
  ten stopped CLI cases. A re-signed identical digest
  invalidated the original enrollment review without registering a Bay.
  A fresh review succeeded and offline enrollment by qualified pin still
  worked after removing the channel head.

- **W1/W2 · Partial — signer disclosure.** Linux debug `3a1863cd600a`,
  eight stopped CLI cases. Full, named, retained and
  batch previews displayed the reviewed signer and release sequence;
  fixed pins did not claim release approval. No key file path displayed.

- **W1/W2 · Partial — full preferences review.** Linux debug `323c18aa6e3b`,
  eight stopped CLI cases. A changed signing sequence invalidated a full
  refresh review despite an identical proposed digest. A fresh review
  succeeded. A channel-qualified fixed pin worked after head removal.

- **W2 · Partial — signed follower batches.** Linux debug `9d4868f3071b`,
  six stopped CLI cases. Two opted-in recipients
  kept their old managed files after a stale same-digest confirmation;
  a fresh batch review updated both. Full preferences checks still apply.

- **W2 · Partial — named profile review.** Linux debug `c79236135d03`,
  two profile units and four CLI cases. After a release changed away
  and back, the same content digest could not revive an earlier named
  `--profile team` approval. Fresh review installed the new release.

- **W2 · Partial — signed follower selection.** Linux debug `dd9b348ff644`,
  two profile units and three CLI cases. A newer signed release blocked
  an earlier exact-head adoption, even after re-signing identical bytes.
  The active digest was accepted; re-signing older bytes made them
  selectable again. Explicit fixed pins remained distinct from following.

- **W2 · Partial — channel signer evidence.** Local and restored-only
  catalogs reported no signer. A trusted empty channel reported its floor
  without a signed head. Publisher and recipient agreed after import;
  changing the stored sequence invalidated the report.

- **W1 · Partial — retained setting names.** Linux debug `bf31c3d2d5da`,
  one profile unit and two CLI cases. Offline comparisons reported
  additions, changes and removals without returning either argument list.
  A profile timer difference remained visible even when the workspace
  override kept the effective interval unchanged.

- **W1/W2 · Partial — retained profile rollback.** Linux debug `12c9c5bb6e07`,
  seven CLI cases and one generation check. Rolling back inherited retention
  kept the workspace timer override. One stopped Draft
  adopted a retained editor revision after the published head advanced.
  Local changes blocked confirmation. The sibling profile stayed pending,
  the channel stayed current, and a separate review returned to the head.
  No follower-wide rollback or live update.

- **I2 · Partial — private restored directories.** Linux Git lab debug
  `4b4e9eb27d0f`, two publication units and ten profile tests. Restore sets
  working directories as 0700. Strict comparison rejected relaxed root
  permissions in both profiles and nested drift in Workspace. Ordinary
  Compare still matched the selected content. No source directory mode
  transfer or Git administrative permission claim.

- **W2 · Partial — complete tool reviews.** Linux debug `4034f3a1f74c`,
  twelve CLI cases and one migration unit. Stopped microVM and Full VM
  configuration fixtures preserved dormant host slots without reporting
  them as guest tools. No VM boot. A private unrecognized host slot
  blocked recipe, removal, manifest, bundle, settings kit and ordinary group
  backup previews without disclosing the filename. Explicit data-only
  rescue remained available.

- **R1 · Partial — post-fork tools.** Linux debug `2c7cc3435619`, seven
  offline CLI cases. Comparing a recovered group to its
  archive and independently retained tool index required the exact installed
  slots. Missing objects, a wrong pin and an unexpected second consumer
  blocked tool coverage without changing the plain data comparison. Same
  host only, no claim about operating the tools.

- **W2 · Partial — shared executable measurements.** Linux debug `9021777ceecf`,
  two sandbox units and eight offline CLI cases. One locked group
  pass reuses a digest only for the same observed private object. Missing
  bytes, different content at the same path and replacement with a standalone
  slot were tested separately. No cross-command cache or launch claim.

- **W2 · Partial — signed kit and shared media.** Linux debug `77092c2eb3f9`,
  four CLI cases including incompatible pin flags. A fresh registry checked
  the original kit against a two-member export. Independently valid indexes
  with a different source, generation or swapped recipes failed pairing.
  Damaged sibling bytes withheld the report. No live installation claim.

- **R1 · Partial — matching group tool index.** Linux debug `743b58209c55`,
  seven CLI cases and a migration unit test. Backup preview and receipt
  identified the separately verified four-member tool bundle. One changed
  executable invalidated the original pairing. No tool index claimed for
  an empty set or skipped verification. No automatic installation.

- **W2/R1 · Partial — separate group tools.** Linux debug `24bde19acb69`,
  four CLI cases with disposable registries:
  verify membership, changed installations, shared bytes and a member without
  tools. Check media with source offline, reject extra entries, altered
  artifacts and substituted recipes. Install one recipe into a new Draft
  without inheriting sibling slots. No guest tools or execution claim.

- **R1 · Partial — recovery input continuity.** Linux debug `fa73326a1464`,
  16 transfer and 12 CLI publication and recovery tests. Offline recovery refused
  a linked archive, a changed key after extraction and an identical copy
  replacing the open source. No independent machine or device-loss test.

- **R1 · Partial — group archive sizing.** Linux debug `88fa342036ff`,
  five transfer and eight stopped CLI cases. Two stopped Drafts including
  Git, excluded home entries and a multi-frame file. No archive on preview;
  stale confirmation rejected and revised estimate matched the published length.
  No claim of independent recovery or filesystem quota enforcement.

- **W7 · Partial — pinned tool counts.** Linux debug `d0a75e6a0376`,
  seven SDK units and six stopped disposable registry cases:
  separate reader handshake, zero slots vs missing object vs custody hold,
  altered inventory rejection and redacted reports. No runtime or guest inspection.

- **W1 · Partial — shortcut cutover.** Linux debug `59bf170abf00`,
  one publication unit and six stopped CLI cases. A replaced destination at lock
  publication left the earlier preferences and generation in place,
  without a receipt or outstanding transition. No protection against
  external renames after publication.

- **I2/R1 · Partial — Git working metadata.** Standalone Linux Git lab
  `613b1dde37fd` (one unit and ten profile tests). Selected file and parent-directory user attributes
  blocked Workspace capture. Repository comparison ignored working
  metadata unless verifying the restored checkout. No ACL transport.

- **W2/R1 · Partial — destination tool check.** Linux debug `66f963ef61f6`
  (four stopped CLI cases). Two slots shared one verified object.
  Offline kit inspection compared the local store with the signed selection and bundle, ignored
  an unrelated invalid object and withheld private output on mismatch.
  No install, provider or network action during the check.

- **W2/R1 · Partial — local kit tool reuse.** Linux debug `1065aa5e5e49`
  (four stopped CLI cases). A second stopped restore
  reused one shared executable. Missing and changed objects, switched
  sources, mixed selectors and a tool-free kit with a store request were
  refused. No provider launch or independent recovery claim.

- **W3 · Partial — inconsistent boot labels.** Linux debug `75ac80d06053`
  (three broker units and two stopped CLI cases). An offline mixed policy
  with an all-zero boot ID blocked boot inventory, filtered deadlines
  and withdrawal even when that row was outside the requested expiry
  window. Separate named removal restored reporting. No real reboot.

- **I2/R1 · Partial — restored Git ref set.** Standalone Linux Git
  profile lab `0a1b7d073edc` (nine profile cases), both Repository
  and Workspace. Strict comparison refused
  extra loose, packed and remote-tracking refs that ordinary selection
  comparison ignores. No remote Git operations or production transfer.

- **R1/W2 · Partial — rescue after tool-store loss.** Linux debug
  `c0b8619bffab` (seven stopped CLI cases). Stopped Draft:
  normal and rescue approvals were not interchangeable. Missing tools
  blocked ordinary review and manifest inspection; a transfer hold or
  pending capture blocked rescue. Imported dirty bytes and verified both
  retained points. No guest, launched tool or independent-device claim.

- **R1/W2 · Partial — recipe measurement.** Linux debug `42e571c41892`
  (one sandbox unit and nine stopped CLI cases). Offline artifact review
  refused an inconsistent shared pin even with matching metadata.
  This checks the explicit review, not host provenance or live launch.

- **R1 · Partial — excluded tool review.** Linux debug `1f89282e7ec6`
  (five group CLI tests). Stopped group backup
  measured one standalone and one shared tool. Replacement of the
  standalone invalidated approval; a fresh review published a kit.
  No tool installation, independent recovery or runtime qualification.

- **R1/W2 · Partial — group tool accounting.** Linux debug `32fd2c6d5c26`
  (five stopped CLI cases).
  `group_tools_reports_each_consumer_without_touching_unselected_bays`
  checks one shared binary in two Bays, changed bytes, missing object
  and an unavailable consumer. No guest, installation or data transfer.

- **W3 · Partial — other-boot cleanup.** Linux debug `c4550e196842`
  (three broker units and one CLI case). Offline mixed-policy unit
  checks a different boot invalidates the review and that removal
  keeps same-boot and legacy grants. The stopped CLI refuses an empty
  selection and mixed selectors. Not a real reboot or live route drain.

- **W3 · Partial — saved boot inventory.** Linux debug
  `c39127c411b9` (two broker units and one CLI test). Offline coverage
  separates synthetic other-boot and same-boot grants from legacy
  grants across four operation types. Stopped CLI checks two registered
  workspaces, redaction and partial output after a damaged policy.
  No reboot, provider or credential access needed for inventory.

- **W1/R4 · Partial — last settings generation.** Linux debug
  `097da4eb09ea` (two upgrade units, eight stopped CLI tests). Tests use
  a synthetic near-limit lock and interrupted legacy upgrade records.
  The final representable generation remains readable; subsequent
  changes cannot wrap or publish an unusable successor. No VM boot.

- **W1/W2 · Partial — stopped command selection.** Linux debug
  `000d912ad939` (one race unit and 12 stopped CLI tests).
  `comparisons_reject_reconfiguration_between_selection_and_inspection`
  selects an earlier generation and checks Config, profile and tracked
  file Absorb, transfer, rename and history commands against the newer
  lock. No concurrent PTY or workload involved.

- **W2 · Partial — retained profile comparison.** Stopped Linux debug
  `19516a638731` (two units including stale selection, two CLI tests).
  `absorb_one_profile_preserves_sibling_pins_and_rejects_stale_or_mixed_reviews`
  compares one retained editor revision against two different approved
  versions while another profile is pending. Checks wrong channel,
  interrupted adoption and metadata-only output. The offline kit unit
  covers a restored pin without a channel head. No activation by Compare.

- **R1 · Partial — blocked kit receipts.** Stopped Linux debug
  `142358834a73` (3 CLI tests).
  `kit_entries_stay_private_and_inert_across_registry_loss` holds stdout
  full across key rotation and Restore. After each publication it takes
  the registry lock independently and runs Verify with the new key or
  Plan with the reviewed UUID before draining the receipt. No guest or
  harness launch.

- **D0/R1 · Partial — publication identity.** Linux offline, debug
  `cee81fd90940` (3 units, 8 stopped CLI cases).
  `displaced_workspace_storage_never_receives_a_success_receipt` replaces
  the workspace store before publication, checks both directories and
  the retained stage, restores the store, then replaces the published
  UUID directory and registry. The original registry retains the UUID
  reservation even when Bay cannot confirm the published path. No
  mount or power cut.

- **D0 · Partial — stalled enrollment reply.** Linux stopped
  `stalled_enrollment_receipt_does_not_hold_registry_or_original` fills
  the receipt socket before confirming Live registration. With the first
  client still waiting, take exclusive registry and original locks and
  enroll an unrelated empty Draft. Drain and compare the first UUID to
  the review and registered plan. No guest or workspace entry launched.

- **W2 · Partial — retained profile discovery.** Offline
  `retained_profile_pages_verify_only_the_selected_channel_and_page`
  covers 18 retained versions, ordered continuation, a malformed
  cursor, corrupt sibling and tail, and metadata-only output. The
  headless kit test also reviews a listed digest before any publication.
  This is content verification, not a signature history or active session test.

- **W2 · Partial — lost profile replies.** Offline Linux `/dev/full`
  control `lost_profile_replies_identify_committed_heads_and_tracking_without_replay`
  checks publication, Track, Update and Untrack against independent
  Resolve and Watch reads. Failed previews and stale confirmations
  must not claim a commit. Not a crash or power-loss test.

- **W2 · Partial — catalog command contention.** Linux offline
  `paused_catalog_reader_refuses_publication_without_consuming_review`
  checks shared reads and publication after release. List, Resolve,
  Publish and signed Import allow a competing writer during receipt
  delivery. A held publisher refuses Update and Untrack before output.
  The legacy VM path reads its pinned profile before registration;
  `installing_an_applied_profile_validates_it_and_never_changes_a_channel`
  checks an offline held writer, captured bytes and the no-profile case.
  No live workstation profile or guest was used.

- **W2 · Partial — selected followers.** Linux debug `0bb405cc75f7`, stopped disposable
  `group_review_covers_only_the_exact_approved_data_revision_and_recipients`
  separates explicit UUIDs from all eligible recipients for profile and
  file approvals. Covers exclusions, changed pins, transfer holds,
  reordered IDs and an unrelated unreadable lock. Not a running or
  cross-host update.

- **W1/R3 · Partial — whole-section removal.** Linux debug `64cfd87aaba3`, stopped Draft
  `hidden_section_conflicts_do_not_obscure_the_current_entry_or_barrier`
  covers malformed inherited argv, an invalid working directory and an
  incompatible hidden Full VM. The four non-Process proposals also check
  the reverse case: removing the override avoids migration. Static settings
  validation, not an image or provider qualification.

- **W1/W2 · Partial — profile publication contention.**
  `paused_publication_never_holds_home_or_follower_review` holds the
  catalog writer while resolving a channel, reviewing follower mappings
  and home inputs, previewing installation and attempting adoption.
  Require busy before adoption intent, no private writes and successful
  installation after release. The stopped CLI must refuse a blocked
  follower preview without emitting an approval ID.

- **W1 · Partial — removing approval overrides.** The stopped Draft
  `empty_local_updates_table_inherits_only_reviewed_approval_sources`
  checks a commented empty workspace section, individual fallback,
  pending profile opt-in and explicit local opt-out. Unknown keys, wrong
  types and unsupported approvals still refuse review without adoption.

- **W1/W4 · Partial — shell inheritance.** Stopped Draft settings
  checks distinguish implicit shells, explicit commands, successor
  shells, headless presets, invalid lower layers and both guest barrier
  proposals. No command arguments disclosed, no image or entry started.

- **W1/W5 · Partial — storage policy inheritance.** Stopped Draft
  `storage_override_review_changes_only_the_selected_fallback` checks
  built-in and host values, preserved sibling settings and invalid
  inherited encoding or pin permission. Preferences, approved lock and
  retained history remain unchanged.

- **W5 · Partial — delayed Apply receipt.** On private synthetic
  trees `late_apply_receipt_cannot_reprotect_a_pinned_or_expired_pair`
  promotes two distinct pairs, replays the older operation and extracts
  both sides of each pair. With one rolling slot, preview and execute
  Unpin, save a Stop point, then reject the expired operation without
  moving protection. History-layer control, not a host exchange or a
  live Stop.

- **W5/W7 · Partial — protected history order.** `bay-execution`
  `omitted_protection_requires_a_truncated_timeline` covers a hidden
  baseline, two visible matched Apply events, stale and duplicate
  protection, and a previously protected point retained as a pin.
  This checks recent history metadata, not checkpoint payload integrity.

- **W7 · Partial — failed observations.** Offline `bay-execution`
  `failed_observations_must_not_include_a_result` distinguishes an
  empty stale refusal from contradictory data, stderr or replay.
  Keep the larger output budget for group inventories.

- **W1/W5 · Partial — removed inherited limit.** In a stopped Draft,
  `explain_removing_retention_override_warns_before_editing_preferences`
  distinguishes a missing lower-layer retention count from no reduction.
  Verify the active lock, local settings and checkpoint list are unchanged.

- **W7 · Partial — named envelopes.** `bay-execution` client and
  stopped `adapter` controls reject positional Hello, Welcome, Request
  and Reply frames. Reordered object fields still negotiate. An invalid
  request ends the exchange after Welcome; no response or work follows.

- **W7 · Partial — execution pipe retirement.** Offline Rust
  `bay-execution` `client_tests` cut a matching reply at every byte,
  substitute another request ID and interrupt the request header.
  Require no second command. A local metadata rejection and a complete
  denial leave framing intact for the next request. In-memory framing,
  not a workload or a remote endpoint.

- **W1 · Partial — two Drafts, one binding.** Stopped CLI case
  `same_folder_drafts_never_share_checkpoint_or_default_approvals` uses
  a single synthetic original. Reject ambiguous selection, another
  Bay's matching override and refresh confirmations and replay after
  releasing the override. Adopt a shared retention change in just one
  Draft. Require both histories and the sibling's lock and preferences
  to remain byte-for-byte or structurally unchanged, with the other
  proposal still pending.

- **W1/W5 · Partial — removing individual checkpoint triggers.** Linux
  debug `2548940c5cf5` passed the stopped
  `draft` case `checkpoint_trigger_removal_distinguishes_hidden_defaults_from_preset_saves`.
  It compares all five fields, including a disabled timer over an inherited
  five-minute setting, an explicit empty event list and two preset-derived
  triggers. Invalid hidden values must not produce a usable fallback.
  Verify the preferences, lock and history stay unchanged.

- **W1/W5 · Partial — checkpoint overrides matching defaults.** Offline
  Linux `bay-cli` unit
  `checkpoint_overrides_can_hold_inherited_values_until_explicitly_released`
  reviews and commits three matching workspace preferences, refuses stale
  confirmations and duplicate overrides, changes the lower layer and
  checks the proposed values. Pending defaults block inheritance. After
  restoring the reviewed layer, all three releases leave Beginning intact.
  A second case holds the built-in three and timer-off values against new
  defaults while still inheriting an unrelated preset. Linux debug
  `53dc032f927b` passed the four stopped `draft` integration cases
  `frequency_override_preserves`, `interval_override_is_separate`,
  `rolling_override_defers` and `inherit_override_rechecks`. No running
  agent, signed approval or interactive session.

- **D2/W5 · Partial — quiet timer race.** Linux `bay-history` unit
  `unchanged_timer_refuses_a_late_edit_without_a_watch_event` discards
  notifications after hashing a matching tree, then changes an existing
  file. Final verification rejects reuse. Beginning still verifies alone
  and the next timer captures the edit. Also check same and changed
  storage layouts and session coverage. Not a live timer or power cut.

- **D3/W6 · Partial — absolute socket cutoff.** Offline Linux
  `bay-broker` unit `publication_cannot_resume_a_pending_socket_write_after_expiry`.
  Fill an unnamed Unix socket, drain it, then try scalar and vectored
  output and flush with either the elapsed deadline or the Unix cutoff
  reached independently. Require a timeout and no new queued bytes.
  A future cutoff permits output. No host clock change, service, real
  credential or remote publication.

- **W4c · Partial — rate continuity.** Offline Linux Rust unit checks
  (`bay-execution` and `bay-cli`, `resources::`). Reuse one observation
  with known host and scope CPU plus read/write rates. A changed workspace,
  run, schema, stale state, duplicate or reversed timestamp or two-second
  gap clears derived rates without discarding raw counters. Aging alone
  preserves the historical reading. Not a live viewer or load measurement.

- **D6 · Partial — supplemental cost admission.** Offline Linux
  `python3 -IB tests/e2e/test_herdr_guard.py` checks that batch and tool
  review refuse high pressure, a high intermediate sample and a missing
  full-stall row, including a malformed final sample after hashing.
  Execution with an invalid row must stop before plan comparison.
  No measurement, model or preview qualification.

- **X4 · Partial — local placement deadlines.** Offline Linux
  `tools/placement`, nightly 2026-08-20, `--features vm-lab`. The
  coordinator, worker pipe, decision exchange and outer lab now share
  a boot-clock check. Exercise the deadline with pending and ready
  futures at simulated suspend, plus decision journal and slot recovery
  tests. Not live helper, guest-suspend or network evidence.

- **X4 · Partial — interrupted placement handshake.** Offline Linux
  `tools/placement`, nightly 2026-08-20, `--features vm-lab`, coordinator
  tests. Cut the reservation or heartbeat by immediate failure or by
  dropping a pending exchange before timeout. Require no second send,
  no accepted grade and no new epoch. The existing confirmed first
  dispatch still requires explicit retirement before reissue. No VM,
  network or independently administered worker.

- **W6 · Partial — WIP recovery admission.** Linux offline
  `python3 -IB tests/e2e/test_herdr_guard.py` checks high and missing
  pressure before any Git or Bay launch with ordinary and combined
  `--casefold --cuts` arguments. No actual Git, Draft, Live or
  publication drill ran.

- **D2/D6 · Partial — [guarded recovery drills](reference/rust.md#rehearse-an-upgrade-and-rollback).**
  Linux offline `python3 -IB tests/e2e/test_herdr_guard.py`. Check
  rollback and both handoff roles before dispatch, block the first
  process launch after synthetic admission and withhold a success
  summary on a failed watchdog, late pressure or a malformed final
  sample (two `some` rows and no `full`). The underlying scripts
  are unchanged. No live restore or two-operator qualification.

- **D6 · Partial — [attempt input layout](#fresh-six-control-run).**
  Synthetic Linux `test_daily_card.py` admission, verifier and evidence
  cases only. The prior preflight matched a nonexecutable host, a
  public kit directory, an extra entry, a missing manifest and a
  same-byte host symlink. Require all five to seal the next unstarted
  slot, preserving the first synthetic result. Reject an altered
  verifier before executing it, old approvals and changed layout at
  preparation and comparison. No live attempt or model turn.

- **D6 · Partial — [copied kit recheck](reference/rust.md#recheck-a-copied-kit-without-launching-it).**
  Linux, synthetic private archive, `python3 -IB -m unittest discover
  -s tests/e2e -p test_preview_kit.py`. Verify a matching extraction;
  refuse changed bytes or modes, missing and extra entries, links,
  aliases and combined check/publish. Restore the original bytes and
  modes and verify again. No extracted program runs. This is not a
  second-host rebuild, signer approval or a restored workspace.

- **D6 · Partial — [package smoke admission](reference/rust.md#build-a-private-preview-kit).**
  Linux offline `python3 -IB tests/e2e/test_herdr_guard.py` checks high,
  unreadable and changing pressure before the first extracted executable.
  Preflight must return 125 with no launch attempt. A denied process
  launch after admission must instead fail and retain the disposable
  registry directory. Archive verification remains nonexecuting.
  No build, executable probe or workspace workload qualifies from this test.

- **W4d · Partial — imported-helper callers.** Linux offline
  `python3 -IB tests/e2e/test_herdr_guard.py` adds 18 refusals for
  [nine additional wrapper choices](reference/rust.md#guarded-development-rehearsals).
  High pressure and an unreadable pressure file must each return 125
  before dispatch. Help requires no scope. These checks do not qualify
  the underlying workloads or change direct invocations.

- **W4d · Partial — shared [rehearsal guard](reference/rust.md#guarded-development-rehearsals).**
  Linux offline `python3 -IB tests/e2e/test_herdr_guard.py` passed
  nine tests. Across the seven direct runners and two guarded launchers
  31 preflight denials returned 125 before any process launch or socket
  bind/connect. Six duplicate host forms returned usage errors. SIGTERM
  during intermediate and final retirement allowed cleanup and still
  failed the run. Nine help paths passed without admission. The pinned
  workspace and clone sources did not change. No workload or server
  ran; live teardown, including Zellij controlling-terminal acquisition
  after exec, needs a separately authorized run.

- **W4d · Partial — admission before private Herdr startup.** Linux
  offline `python3 -IB tests/e2e/test_herdr_guard.py` (six tests)
  and `rust-herdr.py --help` passed. In a Bash conditional, 11 blocked
  inputs including missing and unreadable data, pressure at 1.00% and
  2.46%, and low/high/low samples returned 125 with zero launch attempts.
  An audit hook intercepted the first attempted child after synthetic
  admission. That failure, an interrupted retirement and a late pressure
  refusal each returned 1 and retained the fixture for inspection.
  All three earlier private Herdr scopes were inactive/dead, each with
  a manager teardown record. No matching fixture process or private
  directory remained. No live retry; the exclusion below stands.

- **W4d · Partial — bounded Herdr replies.** Linux debug
  `79dfcc603229`. Both `cargo test -p bay-cli --bin bay -- herdr::frame::`
  Unix socket controls passed: an expired action sent no bytes and a
  partial reply could not extend the deadline. CLI Clippy and Dylint
  passed. **Excluded PTY result:** the ad hoc shell precheck measured
  full memory PSI avg10 2.46%. The shell ignored its failure inside
  an AND-list and ran the disposable `--preferences` rehearsal anyway.
  It finished but is not accepted. No retry. Use an explicit refusal
  branch rather than relying on `set -e` in a function.

- **W4d · Partial — remembered Herdr destination.** Linux x86-64
  debug `1a10a5b43cee`, private Herdr 0.9.5, disposable registries:
  `scripts/rust-herdr.py --preferences --bay target/debug/bay --herdr "$herdr"`
  passed. No opt-in via environment. Saved target worked without flags
  for reviewed New, Inspect and Focus, with separate in-tab entry.
  Dashboard startup and offline inspection worked with a paused server.
  Refused unsafe modes, copied preferences, a workspace recreated under
  the same label, stale reviews after forget/re-save and a new server
  with the same socket path and workspace ID. Explicit valid and
  unavailable overrides left the default unchanged. A lost write reply
  was inspectable; offline forget worked. The separate flags-only
  rerun did not start (full memory PSI avg10 1.45%); no retry.
  After a command-help wording change, `d95dae2a20a7` passed topic
  help and the `rust-palette.py` `history_pages` PTY at 60×12 and
  60×35. Not same-UID protection or a new D6 result.

- **R1 · Partial — stable incremental inputs.** Linux debug
  `4081e18ca139`, private stopped Draft. GDB replaced an input with
  byte-identical ciphertext on a different inode. At `check_pending`
  after stage sync, replacing the base on incremental export or either
  input on Combine prevented publication. At `check_publication` the
  same three substitutions kept the output but withheld success.
  Replacing either input during Combine preview (`verify_rebuilt`) or
  comparison (`check_verified_input`) refused a result. All ten cases
  preserved the last full-export receipt and passed a fresh comparison
  with the original pair restored. Rust coverage rejects extra hard
  links and checks malformed pins before missing inputs or destinations.
  This is local path stability, not media retention or a restore drill
  on independent hardware.

- **R1 · Partial — key changes during capture.** Linux debug
  `281c1f07a4f8`, private synthetic Draft, no real credentials. Under
  GDB, separately replace the generated key with a second key and
  remove it at each of five cuts. Before publication, `export --verify`
  refused without output. At successful `renameat2` return and again at
  `check_verified_input` after authentication, the file survived but the
  old local receipt did not change. After delta ciphertext digest readback
  (`PublishedBackup::check_publication`), no success receipt; restoring
  the original key allowed Combine with the original base. At rollback
  authentication for `mode live`, both cuts preserved the Draft, lock
  and prior receipt without a migration intent. All retained full files
  verified against independently computed ciphertext SHA-256 with the
  original key. Group stage tests also withheld publication on key loss.
  These ten cuts cover observed key changes, not continuing key custody
  or independent recovery.

- **W5 · Partial — frozen Btrfs source.** Linux debug `d31170aaa2d8`,
  kernel `413f66dd459c`, one networkless Q35 guest. Run
  [the snapshot drill](../scripts/rust-snapshot.py) with `--bay BIN
  --boot BOOT --kernel KERNEL` under the recovery lab's user scope
  (10 GiB maximum, swap disabled, 2,048 tasks here). Use the paired
  shell initrd, trusted host btrfs-progs and built-in Btrfs and virtio
  drivers. Only a new 768 MiB raw file is formatted. Initial admission
  refused 2.37% full memory PSI before boot. Once admitted, the first
  kernel run reported the generic boundary error on a nested stub.
  After distinguishing it, the [guest](../tests/recovery/snapshot.sh)
  rejected live nesting, a snapshot with omitted content and selecting
  the omitted directory directly. Export refused an incomplete private
  home before publication but accepted a genuine empty directory.
  With the writer flushed, snapshot start and end fell in the same
  10 ms uptime tick, **not** a latency qualification. Continued edits
  and a rename before enrollment left Beginning independently
  extractable with the old bytes, mode, hard links and symlink, distinct
  from both editor and edited Draft. No automatic snapshot lifecycle,
  application-consistency guarantee, D5 disk result or independent backup.

- **D4/OMP-02 · Partial — composer skip and request counts.** Linux
  debug `87ecbe615d23`, OMP 19.8.14 `91383cac9bee`, 80×24 pyte PTYs.
  In a delegated user scope with the resource guard, `python3 -IB
  scripts/rust-composer.py --bay "$bay" --omp "$omp"` ran standalone
  OMP in an isolated Bubblewrap namespace, then the Process Draft.
  Scripted SSE returned `No_PREDICTION` and then `NO_PREDICTION`.
  Both clients displayed only the mixed-case suggestion. Typing replaced
  it without submitting. Each received two primary replies, two completed
  predictions and three title requests. A second Draft with predictions
  disabled made zero prediction requests and retained the other counts.
  All three journals had exactly two user and two assistant messages
  without suggestion or unsent draft text. The guard and cleanup passed.
  This isolates the case-sensitive display behavior, not the cause of
  any model's spelling. A different inference provider remains untested.

- **D2/R1 · Partial — missing delta receipt.** Linux debug
  `87ecbe615d23`, four incremental and five CLI cases, Clippy and Dylint
  passed. `python3 -IB scripts/rust-cold-git.py --bay target/debug/bay`
  recovered the delta digest after `/dev/full` lost the reply in Draft
  and Live. Wrong pins, earlier valid work, extra archive links and lost
  comparison output refused; repeat inspection matched. Tests covered
  truncation, trailing bytes and same-size home edits with restored
  timestamps. After synthetic source removal all four full/incremental
  forks recovered Git, home, history and tools offline. Same Linux host,
  not independent media. A match needs the unchanged source and a trusted
  base digest; it cannot prove the time or identity of a past export.

- **D2/W4 · Partial — first-frame checkpoint.** Linux debug
  `d5ad16877a7d`. Supersedes the initial-key timing limitation below.
  In a disposable 132×35 `bay -i`, stop the `git_report` thread in
  `runtime::state` immediately after the workspace lock. Verify another
  nonblocking exclusive lock fails. With GDB scheduler locking on the
  main thread only, press `c` at the first `Enter open`. The main thread
  reached `Monitor::defer_observer`. Release scheduling: the selected
  UUID reached confirmation; cancel left the checkpoint list intact.
  `scripts/rust-console.py` also refused a separate writer, recovered
  after unlock and rejected a rename before approval. The unmodified
  first-paint timing passed `scripts/rust-storage.py` without waiting for
  Git. Two refresh tests, `rust-entry-exit.py`'s `preset_picker` PTY,
  Clippy and Dylint passed. Only read-only preparation can run again;
  no retry of confirmed writes. Not a live harness or release test.

- **D2/R1 · Partial — measure before backup.** Linux debug
  `7aaf605a029c`, three `bay-transfer` incremental controls, eight
  `bay-cli` Draft/Live export cases, selected-generation race, Clippy
  and Dylint for both crates passed. `python3 -IB scripts/rust-storage.py
  --bay target/debug/bay` on disposable tmpfs: with 8 KiB free, preview
  reported the exact byte shortfall including reserve, created no output,
  and the real export failed with ENOSPC. After releasing space its length
  matched the preview. The first PTY pass hit busy during initial Git
  observation; waiting for the actual repository row isolated storage
  behavior. This does not settle early checkpoint key timing. No capacity
  reservation, restore or independent-machine evidence from a preview.

- **X2 · Partial — private DefraDB to local peer.** Linux debug
  `7f648bfa868b`, native fixture `007a34a31f28`. Run `python3 -IB
  scripts/rust-peer-projection.py --bay "$bay" --node "$fixture"`.
  Capture the disposable Git observation before entering the private
  network namespace: nested user namespaces do not expose the expected
  root ownership of the Git launcher. Missing and half-rebuilt projections
  refused all three historical signals. After verified replay, each
  offer was recorded once. With the node and relay stopped, sender
  lookup recovered each exchange, the recipient saw the Git, recovery
  and profile flags only, and repeat acceptance failed. Temporary
  registry removed. Not cross-device or production authorization proof.

- **X1/R2 · Partial — derived offer recovery.** Linux debug
  `7f648bfa868b`, 11 peer and CLI cases, peers and CLI Clippy and
  Dylint passed. `python3 -IB scripts/rust-trials.py --bay
  target/debug/bay --offer-recovery` recovered and released the original
  verdict after discarding its Process Trial. The receiver saw no
  operation UUID, Trial UUID, request ID or captured output. With
  Wasmtime helper `3cd54060ab0e`, a one-page module changed the first
  byte of `Zabc` to `X`. Repeating the request with different input
  failed. After removing the disposable module and helper, sender lookup
  returned metadata only and release preview showed `Xabc`. Local
  Git, recovery and profile flags passed. No remote catalog claim.

- **X1 · Partial — sender lost both output streams.** Linux debug
  `9113f0544073`, 25 peer cases and four CLI cases passed, plus CLI
  and peer Clippy/Dylint. The real bridge fixture ran separately. With
  two disposable Drafts, discard stdout and stderr from `peer note`,
  `file`, `reference`, `change --diff` with separate `--request` IDs.
  Keep the selected file's parent in both saved trees. Duplicate
  submissions failed and each sender lookup recovered one private offer;
  receiver lookups returned `[]`. A third workspace confirmed request
  isolation by sender. Local journal only, not remote delivery.
  With `BAY_PINC_BIN` (`ce569d68d4af`) and `BAY_VERA_BIN`
  (`0716994c5bf8`), `cargo test -p bay-peers --lib -- --ignored
  --exact tests::private_pair_requires_real_vera_and_pinc` passed.
  Missing Vera did not erase a sender receipt or allow another offer
  with that ID. Restoring Vera allowed one Receive and no replay.
  The sender's receipt stayed identical after the private decision.

<a id="boot-bound-grant-evidence"></a>

- **W3/D3 · Partial — boot identity compatibility.** Linux offline
  `bay-broker --lib` tests `legacy_and_boot_bound_routes`,
  `saved_grants_do_not_regain`, `a_review_from_a_different_boot` and
  `neither_clock_can_extend`; `bay-cli --bin bay` tests
  `final_group_window`, `expiry_during_review`, `eligibility_must_outlast`
  and `optional_model_horizons`. Compare missing budget, non-nil foreign
  boot and fresh budget on model, package, Git fetch and Git push.
  Advance both absolute cutoffs one second at confirmation on the
  reviewed boot without changing the approved lifetime.
  These are synthetic records and direct policy checks without a
  listener, clock edit, provider request, reboot or frozen build.

- **W3 · Partial — unconsumed reviews.** Linux debug `2446e8ad6f0c`,
  five Rust cases, `scripts/rust-operator.py`, CLI and broker Clippy
  and Dylint passed. Changing only the simulated boot identity refused
  the previous plan before creating an approval head. Same-boot grant
  previews matched without displaying the boot ID. Signed model, Git
  and package grants worked with disposable keys; no real reboot.

- **W3/D3 · Partial — cold grant lifetime.** Linux debug
  `dbe908774c13`, 12 broker and 31 CLI cases, Service routes PTY
  (`NO_COLOR=1`), Clippy and Dylint passed. Two reopened listeners
  refused an expired route, revocation removed a fresh replacement,
  and a new approval restored eligibility. Simulated different boots
  and backward wall corrections withheld access. Group and dashboard
  clocks were checked again after inspection, without combining time
  windows from different model routes. No host clock change, reboot,
  provider request or frozen-kit rerun. An independent D3 successor
  needs new approval on its own boot; this does not qualify a model.

- **D2/W5 · Partial — pinned extraction source.** Linux debug
  `c2f430d3596f`, 11 Rust cases, History extraction PTYs, CLI and
  history Clippy and Dylint passed. `--expect-source` refused a reused
  Beginning after Reset even with identical files, and rejected the
  wrong side of a pair before staging. A retained receipt pin allowed
  extraction and verification after Reset without allowing Undo.
  Inherited recovery passed on one host only.

- **W4/W5 · Partial — History copy checks.** Linux debug
  `34055accf732`, `rust-palette.py` `history_extract` PTYs, eight CLI
  tests, Clippy and Dylint passed. Verified single and paired copies
  and cancelled from the palette. Changed contents, a replaced Beginning
  and a hold arriving during the prompt prevented success. A hold after
  extraction preview also blocked publication. No external-host result.

- **D2/W5 · Partial — verify recovered files in place.** Linux debug
  `5ed19b33d429`, `bay-history` capture and lifecycle, `bay-cli` binary
  and Draft extraction, paired and fork cases (13), both packages'
  Clippy and Dylint passed. Discard the output of an offline Beginning
  extraction and compare it with `bay checkpoint extract origin --verify "$out"`.
  Workspace, Host, paired, inherited and Undo receipt copies matched.
  Extra files, a changed hardlink with original size and mtime, altered
  permissions, an alias and the moved Live original refused. No claim
  about durability after power loss or an independent machine.

- **W1/W3 · Partial — signed launch selection.** Linux debug
  `7b13a30627ae`, `rust-folder-open.py` (disposable OpenSSL keys),
  `rust-operator.py`, palette folder choice, 18 Rust cases, CLI Clippy
  and Dylint passed. Moving the invoking directory out of its binding
  during Start approval stopped bare Open, shell override, Start and
  Exec. No batch proof file appeared. Stable implicit batch, shell,
  two-Draft default override and explicit UUID after move succeeded.
  Not an extracted-kit or VM result.

- **D2 · Partial — full-controller spelling checks.** Linux debug
  `a6561f98f840`, `rust-clone.py --interrupt`, both formats. On
  sensitive tmpfs, each case pair and composed/decomposed Unicode
  pair retained both spellings with distinct bytes, unchanged history
  and no leftover staging. `--casefold /tmp` refused before cloning:
  this mount cannot set `+F`. See the later
  [guest-hosted control](#d2--folding-clone-destination--partial).

- **D2 · Partial — withdrawal after materialization.** Linux debug
  `a6561f98f840`, `scripts/rust-clone.py --bay target/debug/bay --interrupt`
  passed with balanced SHA-1 and restricted SHA-256. At the GDB cut the
  stage contained the seed, newline path and relative link; the intended
  destination was empty. Withdrawal prevented installation without
  changing history or retaining scratch or scope. Restoring access did
  not revive the interrupted approval: exit 1, stale review, no fetch.
  A new approval installed the fixture. Not a release or folding-disk run.

- **W1 · Partial — folder changes during cold review.** Linux debug
  `a6561f98f840`, folder Open, palette folder choice and queued approval
  PTYs, 11 Draft default tests, one reconfiguration test, Clippy and
  Dylint passed. Switching defaults during Later or Adopt refused launch
  without changing approved settings. A UUID launch ignored the switch;
  a stable folder accepted adoption. No guest or independent result.

- **W6 · Partial — full-window loopback publication.** Linux debug
  `ad28a35bec6a`, `scripts/rust-wip-publish.py --bay target/debug/bay --pressure`
  passed. The POST stalled for 120.78 s (115–125 s tolerance);
  CLI exit 1 at 121.41 s, unconfirmed. The receiver had 48,918 body
  bytes readable at both 2 and 100 seconds. Only after CLI exit did
  it drain to EOF: 2,539,286 of 8,391,763 bytes. The additional
  2,490,368 bytes could have been queued upstream; **arrival time does
  not establish when the sender wrote them**. Reusing the approval
  failed as already attempted, with no second network request pair.
  Ordinary SHA-1 and SHA-256 cases also passed. Not TLS, an extracted
  build or an external account.

- **D3 · Partial — backpressured TLS.** Linux broker source test,
  ordinary socket expiry case, Clippy and Dylint passed. The opt-in
  test requires `/usr/bin/openssl` for an ephemeral local certificate.
  Run `cargo test --locked -p bay-broker --lib pending_tls -- --ignored --nocapture`.
  Each unnamed socket had 213,278 bytes of ciphertext already queued.
  After draining exactly those bytes, the next TLS flush admitted
  65,558 bytes on the active control and zero on the expired one
  (`TimedOut`). Counts vary with buffering. The fixture sets the
  transport deadline, not the system clock. This does not qualify TCP,
  physical suspend, a packaged controller or an actual 120-second send.

- **D0/D1 · Partial — full-controller folder launch.** Linux debug
  `ad28a35bec6a`, [folder Open drill](../scripts/rust-folder-open.py)
  and `rust-palette.py` folder-choice PTYs passed. Seven attachments
  checked fresh challenges, private UUID markers and shell continuity
  across three offline Process Drafts. Bare Open followed the renamed
  default and nested fallback. Explicit Open reached the other writer.
  Stale confirmations, replaced directories and ambiguous mutations
  failed. Not a clean extraction or independent host result.

- **W1/W4 · Partial — dormant folder preferences.** Linux debug
  `ad28a35bec6a`, four Draft tests, `rust-palette.py` folder choice
  PTYs, CLI Clippy and Dylint passed. Both consoles showed an inactive
  child preference separately from the effective parent. Replacing the
  child directory, damaging its record and clearing the preference
  preserved parent selection. No workload launch or readiness claim.

- **W1 · Partial — one-change folder defaults.** Linux debug
  `b9eaea3df6cb`, four Draft integration cases, signed default PTYs
  from `rust-operator.py`, CLI Clippy and Dylint passed. Set and Clear
  approvals stayed retired after cycling back to identical settings.
  GDB replaced the folder at the final check for each operation. Both
  refused without changing the choice; fresh reviews then succeeded.
  Does not protect against rollback of the entire host registry.

- **W3/W6 · Partial — elapsed upstream write limits.** Linux debug
  `473cd253304c`, eight broker integration cases, three clock/publication
  unit tests, WIP observer, `rust-wip-publish.py`, broker Clippy and
  Dylint passed. After a pending socket write, expiry blocked ordinary
  and vectored writes on the drained socket. A synthetic withdrawal
  before the acknowledgement left an unconfirmed reservation and no
  automatic resend. No actual suspend or external provider involved.

- **D4 · Partial — short trusted host label.** Linux debug `8cc791a8577d`,
  three Draft integration cases, CLI Clippy and Dylint passed. Both
  modes print mode first and eight ID digits without the name. Stale
  pinned labels after rename produced no stdout. Not proof of tab
  ownership, active title visibility or unique prefixes.

- **W4/W6 · Partial — Git fallback in the console.** Linux debug
  `ed86f8855b25`, `rust-wip-publish.py` SHA-1 and SHA-256 PTYs, WIP
  adapter observer, CLI Clippy and Dylint passed. Plain `wip find`
  reported save two; after damage, **W → f** found save one without
  exposing the commit or registry path, replacing the damaged bundle or
  sending a request. Synthetic local HTTP only.

- **W6 · Partial — offline Git recovery search.** Linux debug
  `a51ff3e1f18f`, `rust-wip.py` (SHA-1 Draft, SHA-256 Live), adapter
  WIP observer, CLI Clippy and Dylint passed. `wip find` skipped a broken
  newest bundle, paged past invalid receipts including the maximum u64
  number, rejected a conflicting number and returned no result without
  creating a shelf. Local integrity only, not proof of a remote copy.

- **W6 · Partial — ambiguous WIP numbers.** Linux debug `4d431343a29c`,
  `rust-wip.py` (SHA-1 Draft and SHA-256 Live), adapter WIP observer,
  CLI Clippy and Dylint passed. Two internally consistent receipts for
  different saves at number one blocked inspection, comparison and clone
  preview. Identical duplicates and independent recovery with a damaged
  latest pointer passed. No remote durability or rollback claim.

- **R1 · Partial — group fork output stalls.** Linux debug `c9946e9ffc07`,
  four group tests, one replacement cleanup test with stderr sent to
  `/dev/full`, CLI Clippy and Dylint passed. A synthetic fork blocked on
  a full 4 KiB stdout pipe at both preview and publication. Neither
  retained a staging directory; only confirmation created the destination.
  After draining, the receipt and recovered project bytes matched.
  Not a power-loss test or a secure-erasure guarantee.

- **R1/X3 · Partial — group directory identity.** Linux debug
  `471156822daf`, member replacement unit test, 11 group backup, fork,
  rename and receipt cases, CLI Clippy and Dylint passed. Refused a
  replacement directory and an alias pointing to the previously locked
  inode. Original path restoration and whole-group archive comparison
  passed. Not protection against hostile concurrent host writers or
  evidence of independent-device custody.

- **D2/W6 · Partial — stalled clone reply.** Linux debug `04321a49b204`,
  `rust-clone.py`, `rust-wip.py`, CLI Clippy and Dylint passed. While
  the Restricted clone blocked on a full output pipe, a second controller
  verified local HEAD without a network request and found no staging
  directory left. Closing the pipe produced non-retry guidance. Local
  fixtures only; no physical disk sync failure injected.

- **D2/W6 · Partial — exact checkout paths.** Linux debug `52a733c94d98`,
  `rust-clone.py`, `rust-wip.py --casefold`, shell syntax, CLI Clippy
  and Dylint passed. SHA-1 and SHA-256 remote clones refused a missing
  empty subtree and installed nested names with LF and a symlink. The
  shared checkout script rejected merged spellings on private casefold
  tmpfs after Git reported success. Full Bay in that user namespace
  refused `/usr` ownership; full WIP recovery ran on case-sensitive
  storage. Not a disk-backed or full casefold launcher qualification.

- **R1/W7 · Partial — delegated single-step review.** Linux debug
  `f3e212dd8a4c`, five transfer and three adapter tests, CLI and transfer
  Clippy/Dylint passed. Used CLI previews for Advance, Stage and Publish,
  refused changed torn bytes at the same verified offset, mode mismatch
  and a second step after successful inspection. Checked launcher
  diagnostics for malformed pins and conflicting limits. Same host only.

- **R2 · Partial — dual-clock operation bounds.** Linux debug
  `789360dd34bf`, 16 pipe and transfer, two clock and download, 15
  adapter tests, `rust-trials.py`, execution and CLI Clippy/Dylint passed.
  Exercised elapsed wall time with boot time remaining at spawn, in a
  running pipe, at upload publication and download collection. Compared
  siblings and imported results with the original admission windows.
  Synthetic deadlines; did not change the host clock or suspend the laptop.

- **W4/W6 · Partial — opt-in Git WIP alerts.** Linux debug `ae37944a77aa`,
  three Draft alert tests, desktop and adapter observer tests, CLI Clippy
  and Dylint and `rust-wip-publish.py` passed. SHA-1 and SHA-256 fixtures
  covered acknowledged and uncertain sends, contention, corruption,
  missing baseline plus paused or damaged policy, combined retention,
  duplicate flags and unavailable delivery. No new HTTP requests during
  scans. No real desktop bus, credentials or remote service used.

- **R2 · Partial — Trial file transfer deadlines.** Linux debug
  `7efe4b03e5c8`, eight execution transfer tests, one download boundary
  test, six adapter tests and `rust-trials.py` passed. Denied publication
  after staging removed the private tree and left the destination absent;
  a late download withheld descriptors and bytes. Execution and CLI
  Clippy/Dylint passed after the callback lifetime rename. Not cancellation
  of an in-flight rename or a stalled pipe write.

- **W4b/W6 · Partial — Git WIP comparison in the console.** Linux debug
  `5fcd1bf5887b`, `rust-wip-publish.py` (80×24 and plain PTYs),
  `rust-wip.py`, WIP adapter observer, CLI Clippy and Dylint passed.
  Checked both matching, edits only, HEAD only and replacement of the
  latest save while the dashboard waited. No private paths or extra HTTP
  requests in either format. Not a guarantee against concurrent editors.

- **W6 · Partial — Git WIP case fidelity.** Linux debug `5a2b8958332b`,
  `rust-wip.py`, `rust-wip-publish.py`, WIP adapter observer, shell syntax,
  CLI Clippy and Dylint passed. SHA-1 Draft and SHA-256 Live recovered
  both tracked spellings and an untracked case variant while excluding
  the ignored alias of a force-added file. Empty-index saves recovered
  with both `core.ignoreCase` values. Case-sensitive storage and local
  smart HTTP only, not independent restore or hosted credentials.

- **W4/W6 · Partial — pending Git operations.** Linux debug
  `37c7ab4121ba`, two parser and six Draft, group and adapter tests,
  `rust-resources.py --bay target/debug/bay`, shell syntax, CLI Clippy
  and Dylint passed. A clean-diff merge remained visible in Git review.
  Reftable operation refs blocked a clean reading, same-named branches
  did not. Bisect log alone blocked a Live reading until removal. Local
  observations only; no guest, remote fetch or push.

- **R2/X1 · Partial — stopped Trial deadlines.** Linux debug
  `598a5fc3a870`, one clock unit, three Draft and four adapter tests,
  `verdict_requires_matched_typed_consent_and_exact_encoded_budget`,
  `scripts/rust-trials.py --bay target/debug/bay`, CLI and peers Clippy
  and Dylint passed. Simulated exhausted same-boot budget with future
  wall expiry, different boot and old records. Peer offer sealing refused
  a spent boot budget, wall expiry and rollback without publishing an
  offer. No real reboot or host clock changes. After reboot the stored
  Unix deadline remains authoritative.

- **W4d · Partial — launcher-bound labels.** Linux debug `2cebe7a74400`,
  five Draft indicator cases, `rust-approvals.py` and `rust-console.py`
  PTYs, CLI Clippy and Dylint passed. Wrong owner, name, noncanonical
  generation and rename did not print a replacement indicator. No
  external multiplexer, pane ownership or live title claim.

- **W3 · Partial — consistent runtime route samples.** Linux debug
  `37301807a22b`: dual-clock unit, three listener cases, `rust-routes.py`
  `--runtime`, broker Clippy and Dylint passed. Rotation during a visitor
  invalidated the whole sample without provider traffic. No promise of
  access after observation; no external provider involved.

- **W2/W6 · Partial — returned VM profile recovery.** Linux debug
  `caca1d20cbdd`, eight Draft cases with `umask 077`, CLI Clippy and
  Dylint, `rust-palette.py` PTY cases `returned_profile`, `profile_settings`
  and `returned_guest`. Synthetic stopped microVM and Full VM homes:
  detected and preserved drift, repaired via console and CLI, refused
  machine, transfer and capture markers. No hypervisor or live guest return.

- **W6 · Partial — migration profile readiness.** Linux debug
  `02d48bbe5779`, `managed_file_status` and `migration_check_reports`
  Draft tests, CLI Clippy and Dylint. Pending publication alone did not
  block migration. Private drift and missing installed pins produced
  separate redacted blockers. No VM launch or cutover in these checks.

- **W2 · Partial — preserved edit pages.** Linux debug `38ebfbe6b821`,
  three `bay-profiles` repair cases and three Draft CLI cases covering
  follower adoption, excluded bytes and purge. Both packages passed
  Clippy and Dylint. Inspected gaps up to `u64::MAX`, private setgid
  directories, an absent record, changed bytes and a later-page link.
  Disposable local state only. Listing is not a backup or recovery proof.

- **W3 · Partial — active lease clock.** Linux debug `aeb0359f2bbd`,
  one dual-clock case, seven isolated broker integration tests,
  `rust-routes.py --bay target/debug/bay --runtime`, broker Clippy and
  Dylint. Checked strict minimum windows with a simulated clock step,
  expiration, rotation and replacement through disposable listeners.
  No physical suspend, live account, external model or restart clock claim.

- **R2 · Partial — active execution deadlines.** Linux debug
  `dff19f6dc418`, seven execution pipe tests, 14 adapter cases,
  `rust-trials.py --bay target/debug/bay` under delegated systemd and
  both packages' Clippy/Dylint. Expired admission refused spawn. A real
  stale local socket at exit preserved a verifiable Stop checkpoint,
  reported pending cleanup and blocked another command. Temporary
  registries only. No physical sleep or cross-reboot clock test.

- **R1 · Partial — reviewed Resume.** Linux debug `fd037b25bee0`,
  30 transfer unit tests, four adapter and two Draft caller tests,
  transfer and CLI Clippy/Dylint. Replayed progress, increased an
  absolute ceiling, changed pacing, inserted a torn byte, staged,
  published and cancelled in private temporary directories. Old IDs
  did not authorize another write. No remote disk or custody transfer.

- **W4c · Partial — shared memory events.** Linux debug `bca15945bfba`,
  14 resource and batch cases, CLI Clippy/Dylint, `rust-resources.py`
  in ordinary delegation and `scripts/bay-delegate --memory-max 2G --
  python3 -IBu scripts/rust-resources.py --bay target/debug/bay --require-memory`.
  Compared terminal and batch totals between kernel reads, checked both PTY
  views, legacy protocol refusals and stopped state. The drill stopped
  its disposable runs. Local-only mount handling used parser tests; no
  intentional OOM, physical suspend or inference workload.

- **W4c · Partial — Work and recovery timer.** Linux debug `4a67cc34512b`,
  delegated Process, `rust-resources.py` (interactive and plain PTYs),
  `rust-grace.py`, three warning/cleanup unit tests and CLI Clippy/Dylint.
  Observed off, stopped, waiting, legacy counts without a timer, and a
  countdown with only a detached extra shell in the original run. Both
  drills used disposable registries and stopped their workloads. The scope
  did not expose memory accounting; no RAM-charge qualification here.

- **X4 · Partial — suspend-aware placement lab.** Linux `bay-placement`
  (`vm-lab`, nightly 2026-08-20), 17 clock, coordinator and slot tests,
  Clippy and Dylint. Simulated a boot clock jump during a pending send and
  a ready reply on a single-thread runtime. Neither proceeded after expiry.
  No machine suspend, VM pause, model run or distributed qualification.

- **X2 · Partial — last sampled group evidence.** Linux debug
  `17f7f02d841f`, three catalog unit cases, group observation CLI,
  `private_defra_scoped_projection` and both packages' Clippy and Dylint.
  Compared explicit Git and recovery evidence across synthetic isolated
  native stores, including missing rows. A later unfiltered observation
  did not change a Git sample's timestamp. A stale outside projection
  blocked a historical sample. No real peer audience or custody change.

- **W5 · Partial — checkpoint clock.** Linux debug `58c8f757f456`,
  `rust-grace.py`, two cleanup unit tests, CLI Clippy and Dylint passed.
  A failed automatic Stop restarted the clock. A separate offline Process
  Draft PTY saved manually, wrote a note, detached and observed a real
  one-minute timer commit. After Stop, extracting the timer point
  recovered the exact note. Cleanup suspension was unit-tested, not a
  process-level cleanup fault injection.

- **W7 · Partial — dedicated model reader.** Linux debug `eda1049b801f`,
  six execution group tests, six adapter cases, Clippy and Dylint for
  both packages passed. Fixed 60-second Process check passed, then failed
  on named revocation. Wrong capabilities, payloads, durations, ordinary
  reports and checked non-Process model rows were rejected. After changed
  membership, restoring the old registry did not revive a stale reader.
  No real account, provider evaluation or transfer authority.

- **W3/W7 · Partial — group model window.** Linux debug `b59aeabe3d05`,
  five group adapter tests, three route and deadline unit tests,
  `rust-routes.py --runtime`, CLI Clippy and Dylint passed. Two stopped
  Drafts required independent leases. Withdrawing a longer optional
  lease blocked the 30-minute check, not ordinary readiness. A longer
  alternative did not rescue a short or missing named grant. Synthetic
  metadata and local listeners only, no provider evaluation.

- **W1/W4 · Partial — idle vs verified empty.** Linux debug `e043f1f0694b`,
  `rust-routes.py` Settings review, `rust-palette.py` `idle_review`
  for approved Stop and Keep, four runtime empty-clock tests and CLI
  Clippy/Dylint passed. A one-minute startup timeout did not shorten
  simulated ten-minute grace. No new real-time shutdown qualification.

- **W4 · Partial — preset inheritance.** Linux debug `c01ea812e102`,
  four History PTYs below plus CLI Clippy and Dylint passed. Keyboard
  cancellation at 60×12, pointer hover and preview at 100×32, matching
  CLI approval ID and confirmation restored the built-in preset. The
  Inherit choice disappeared after removing the override. This is a
  local terminal result, not a desktop or guest qualification.

- **W1/W5 · Partial — remove one checkpoint override.** Linux debug
  `24ab34ab3c90`: five Draft tests (inheritance, profile absorption and
  three overrides), retention edit unit, `rust-operator.py`, four History
  PTYs below, CLI Clippy and Dylint passed. Changed defaults blocked
  confirmation; a pending profile head stayed pending. Removing an
  explicit zero exposed the built-in zero and advanced generation with
  a receipt, without changing history. At 60×12 the review showed
  override removal, source and rolling limit before cancellation.
  This does not qualify external file edits concurrent with publication.

- **W4/W5 · Partial — History timer.** Linux debug `9e801431499b`,
  disposable `scripts/rust-palette.py` PTYs (`history_timer`,
  `history_frequency`, `history_retention`, `narrow_recovery`). At
  60×12, early confirmation cancelled, an intervening manual save
  invalidated the review and a new approval kept the history intact.
  CLI Clippy and Dylint passed. Signed settings still require host CLI.

- **W5/W1 · Partial — workspace checkpoint interval.** Linux debug
  `1b3c0d8993fe`, three override tests, settings edit unit test and
  `scripts/rust-operator.py`: stale history, changed minutes, pending
  edits, inherited settings isolation, signature refusal, acceptance,
  replay and zero/off passed. In an empty offline Process Draft confirm
  `bay checkpoint interval 1`, write a note, detach, wait for the history
  index replacement and Stop. Observed Stop, Timer, Beginning in order;
  extracting Timer returned the exact note. CLI Clippy and Dylint passed.
  No sleep-based production guarantee or guest timer qualification.

- **W4/W6 · Partial — Git working directory.** Linux debug
  `26e31c17e872`: real clean alternate trees selected by `core.worktree`
  raised attention in `git_counts_` and `group_git_` rather than
  supplying counters for the wrong target. The original selection
  recovered with `..` or unset. Two Git parser tests, shell syntax,
  CLI Clippy and Dylint passed. No fetch or guest boot; concurrent
  repository changes remain outside the point-in-time guarantee.

- **X2 · Partial — group evidence at an earlier cutoff.** Linux debug
  `2bef193479da`, catalog coverage and CLI `observation_coverage` tests,
  plus `private_defra_scoped_projection` on the disposable native node.
  The selected members matched across journal and DefraDB, including a
  prefix before the first event. A damaged later event or incomplete
  operator projection blocked an earlier lookup. An upper clock bound
  did not age recent samples into expiry. Both packages passed Clippy
  and Dylint. This does not reconstruct older membership or prove live
  access, remote sync or backup availability.

- **W3/D3 · Partial — optional model prerequisite.** Linux debug
  `81901ecf92a7`, `scripts/rust-routes.py --runtime`: stopped and exact-run
  `--check --require-model` distinguished offline, no grants, optional
  model only, missing required Git, short model lifetime, withdrawal and
  replacement epoch. Synthetic credential `IN_ACCESS` stayed clear for
  both checks with and without a minimum interval. Actual Start was
  measured separately from inspection. Two CLI and two route unit tests,
  Clippy and Dylint passed. No provider contacted or inference attempted.

- **W4/D3 · Partial — pending settings at cold Open.** Linux debug
  `4b29e7562960`, `scripts/rust-console.py --stop-review`, disposable
  Process Draft: a second client started the workspace during the
  preferences prompt. Choosing Later in direct Open and in the dashboard
  left the new run without a primary. Direct Open refused and the library
  returned to selection. The pinned launcher and viewer races, CLI Clippy
  and Dylint also passed. This does not exercise a guest or real agent.

- **W4/D4 · Partial — pinned host launcher.** Linux debug host
  `42b76a52b6c8`, disposable Process PTYs, `scripts/rust-console.py
  --stop-review`: a cold approval refused an intervening Start, a warm
  approval rejoined the detached primary and refused a replacement run.
  Open and Watch refused a viewer disconnect during a partial admission
  request; the existing writer kept control. An earlier pass timed out in
  the independent search-to-checkpoint screen; the full repeat passed
  without extending deadlines. CLI Clippy and Dylint passed. No guest,
  model, external multiplexer or frozen-kit qualification in this drill.

**W7/W3 · Partial — fixed group reader** (Linux debug `65ca4fd4d98c`).
Six SDK and five adapter tests passed. Separate pipes exercised the
general, ordinary pinned, closure and fixed-window readers. A 60-second
reader denied 0, 59, 61 and 86400, nonempty input and ordinary checks;
inventory and the agreed check succeeded. SDK rejected changed thresholds,
wrong schemas and stale inspected generations. CLI help, Clippy and
Dylint passed. No grant reservation or cross-machine readiness claim.

**W3/W7 · Partial — group lease window** (Linux debug `809ce36d3c3b`).
Ten focused unit, two adapter and six group tests passed, plus Clippy
and Dylint. A deterministic final horizon rejected equality, retained
a grant one second beyond it and preserved another member's unrelated
failure. Synthetic grants exercised missing, wrong-operation, eligible,
short-window and revoked states without starting a member. The final
clock check does not serialize policy changes across all members.

**W5/D2 · Partial — Restore CLI inspection** (Linux debug `f4271313ff01`).
Five `draft` tests and the selection-generation regression passed.
`-n --text FILE` preserved Live, selected Draft and Undo plan IDs;
an out-of-scope file, ambiguous flag, changed generation and combined
inspection/confirmation were refused. Explicit `--text=--confirm` read
the named fixture. Help, Clippy and Dylint passed. This is a local text
review, not a history export or a limit on the scope of a confirmed write.

**W5/D2 · Partial — inspect Restore before writing** (Linux debug
`35090ab19f0c`). `rust-palette.py`’s `narrow_recovery` PTY drill showed
current → proposed text for whole-project Restore, selected-path Restore
and Undo at 60×12 Live and 78×12 Draft. Inspection left files unchanged;
a fresh review restored the long path and Undo recovered its edits.
Queued approvals cancelled. Four scoped capture tests passed, including
unselected paths, stale trees and root-only permission changes. Clippy
and Dylint passed. Text inspection is not a permissions or binary diff.

**W4/D5 · Partial — where edits land** (Linux debug `a063ab467766`).
`rust-console.py --stop-review` exercised Next open for an empty Draft,
a Draft with approved exchange and Live, both Draft checkpoint reviews,
and the 40×12 occupied-terminal menu with exchange disabled. Clippy
and Dylint passed. These are policy descriptions, not a fresh comparison
of the original or authorization for Apply.

**R4/D2 · Partial — interrupted v1 upgrade** (Linux debug `a4ced70b8879`).
Seven legacy transfer tests and two CLI upgrade tests passed. Independent
seals of the same source, missing archive, changed key, altered staging pin,
old unpinned and current journals exercised with disposable files. Both
journal formats published the expected project and verified protected
history after recovery. The registry recheck follows tombstone sync;
it cannot make independent storage changes atomic with the rename.
Help, Clippy and Dylint passed. No new guest boot, power cut or independent
restore claimed; keep the key and backup stationary through publication.

**D2/R1 · Partial · Stable comparison inputs.** Linux debug `43d6ce395bc2`.
Two `bay-transfer` tests exercised verified receipts and replacement of
a key or an identical archive while comparing. Eight `bay-cli` Draft
and group cases covered Live, stopped export, selected and whole forks,
lost replies and rotation. Clippy and Dylint passed. Changed inputs
prevented a match, not later changes after the check. No independent
device or power-loss claim.

**D2/D4 · Partial · Cold OMP and Pi recovery.** Linux debug `8c0a655ed340`.
Ran the [two-operator drill](../scripts/rust-cold-handoff.py) locally
with `prepare` then `receive --compare-import`, both `--harness omp`
and default Pi, each with and without `--with-tools`. Four synthetic
round trips passed after source registry removal. Wrong adapter refused
each time. Dirty Git, private home, note, pinned history, fresh journal
and OMP attachment matched; restored tool slots stayed offline. Temporary
registries and fixtures removed. Still requires independent operators and
hardware; no harness, model, account or frozen-kit attempt.

**W4 · Partial · Preset blockers by name.** Linux debug `8c0a655ed340`,
`scripts/rust-entry-exit.py`, Clippy and Dylint. Plain `plan` separated
a missing directory and staged executable from an unclaimed command.
Interactive Next open identified unusable prior records for shell and
command presets but not Start only. Neither view showed private arguments
or record text. This is a stopped preview, not program admission.

**I2/R1 · Partial · [Exact restored checkout](../tools/programmable/git/PROFILE.md#comparing-after-a-lost-restore-reply).**
Linux lab debug `f7ab81cf0e01`, four unit and nine profile tests,
Clippy and Dylint. After source loss, `compare --restored` recognized
both profiles and refused unexpected paths, staged changes, permission
and link replacements, a missing empty file and a reappearing deletion.
Only the selected history and restored index and working paths are in
scope. This is not a general backup or a stable transfer format.

**W4 · Partial · Next open record checks.** Linux debug `212109e6c0d8`,
`scripts/rust-entry-exit.py`, Clippy and Dylint. Interactive and plain
previews reported a blocked shell and an unclaimed command with damaged
prior harness records. Neither exposed the private marker. Removing the
blocker allowed normal entry. This checks local records, not inference.

**I2/R1 · Partial · Git publication identity.** Linux lab debug
`673e3c97adc0`, four unit and nine profile tests, Clippy and Dylint.
A replaced parent and substituted staging item refused publication.
A different final object failed confirmation without removing that object.
The lab still requires a trusted stationary parent and quiescent source.

**W4/W6 · Partial · Local Git ancestry.** Linux debug `a43e57c3d925`,
two parser tests, Draft and group Git controls, shell syntax, Clippy and
Dylint. A synthetic replacement commit made ordinary Git count one ahead
and two behind. Bay counted one ahead and none behind against the same
local upstream, leaving the replacement intact. No remote fetch or push.

**W4/D2 · Partial · Cold entry custody.** Linux debug `c6614a352798`,
seven Draft tests, `scripts/rust-entry-exit.py`, Clippy and Dylint.
The four endpoint names and transfer hold blocked cold inspection, selection
and reset, including a previously reviewed reset. The selected Pi journal
verified after marker removal. An initial PTY run hit contention after
killing the picker; the drill now waits for normal observer exit before
reading history. No independent-machine recovery claim.

**W4 · Partial · Combined preset inspection.** Linux debug `bd0ce2aef349`,
`scripts/rust-entry-exit.py`, Clippy and Dylint. `entry list --check`
distinguished alias replay policies, unreadable claims, invalid Pi state,
missing and linked folders, missing tools and broken mounts. Both abandoned
control and batch sockets blocked all four inspections without deleting
either socket. No external program availability or model readiness claim.

**X4 · Partial · PINC completion.** Linux placement debug `3b7c9d232ede`,
22 tests, Clippy and Dylint. Real PINC endpoints on unnamed Unix datagram
pairs exchanged an epoch-specific revocation and confirmed the clean
close. One trailing byte on either stream failed the exchange. No host
network listener, VM, remote node or production scheduler was involved.

**X4 · Partial · PINC placement protocol 3.** Linux placement debug
`ac5edbaf8de1`, 21 local tests, Clippy and Dylint. Both admission directions
refused versions 1 and 2, a different identity and the wrong direction.
The checks exercised the PINC admission policy, not a live connection.

**X4 · Partial · Revocation confirmation.** Linux placement debug `e022230412a6`,
20 protocol and journal tests, Clippy and Dylint. Use matching binaries in
both guests. Revocation now names the job and epoch after a worker restart.
A bare acknowledgment, wrong job or earlier epoch could not confirm
revocation or erase the accepted result. Local protocol checks only.

**X4 · Partial · Low-memory heartbeat.** Linux placement debug `d37acd91768c`,
19 protocol and journal tests, Clippy and Dylint. A synthetic worker
admitted exactly 32 MiB available. One KiB below that on its first or
subsequent heartbeat withdrew start permission. Neither recovered memory
nor a restart reopened the epoch. Explicit retirement was still required.
No live guest pressure or cross-host scheduling claim.

**W4/D4 · Partial · Native cold prediction.** Linux debug `e7f0b9434832`,
six entry, three Draft and two group tests plus Clippy and Dylint on
both packages. An invalid OMP record withheld the Pi prediction without
revealing its contents. A blocked Pi marker still allowed a session
checkpoint. Removing the blocker restored the original predicted ID.
This did not exercise a live provider or a released kit.

**R1 · Partial · Transfer journal capacity.** Linux debug `4e3be2116717`,
35 transfer and three adapter tests, Clippy and Dylint. Synthetic capacity
cases refused six and admitted seven free inodes. Unreported capacity
remained unknown and did not bypass the byte reserve. Fresh preview checked
the actual destination without staging. Not a quota or space reservation.

**I2 · Partial · Offline staging review.** Standalone Linux debug
`bay-git-profile` `39f20e7b9457`, nine profile tests, Clippy and Dylint.
Verified separate HEAD/index and index/work changes including raw names,
link-to-file conversion with identical bytes and executable mode. An empty
index with 16,385 staged deletions passed Restore, strict Git fsck and
Compare. Inspect reported the full count and marked the list truncated.
This does not transfer approvals or install files into a running Bay.

**I2/I4 · Partial · Git capture drift.** Standalone Linux debug
`bay-git-profile` `2425006f879f`, three unit and seven profile tests,
Clippy and Dylint. Writes reverted after source capture to a nested
tracked file, loose HEAD branch ref or index each invalidated the pending
sample. Fixed inventories still passed the independent reader. This
requires quiescent sources; it is not cross-store snapshot isolation.

**W4 · Partial · Preset approval.** Linux debug `6e6e55a982e2`,
`scripts/rust-entry-exit.py`, deferred refresh regression, Clippy and
Dylint. The picker refused a command and custom shell on damaged Pi
state without exposing the record. Start-only review remained available.
A separate workspace lock still blocked approval. Cancelling a review
with a queued inventory failure surfaced stale authority before polling.
No guest preset support implied.

**W4/D2 · Partial · Native selection before Open.** Linux debug
`a0d306af11d5`, `scripts/rust-entry-exit.py` on disposable PTYs, Clippy
and Dylint. With one rolling slot, a malformed Pi selection blocked
both command and primary shell without replacing the previous save.
After repair the command ran once; a second damaged selection blocked
the successor shell without replacing the Open point or losing the
successful exit receipt. Not a live provider or guest test.

**W3/W4 · Partial · Group service window.** Linux debug `8739a5b74d17`.
Eleven focused group, adapter and route tests, Clippy and Dylint. A five-minute
saved grant passed 0 and 60 seconds but blocked 3600 and 86400. Invalid
windows and stale revisions failed without a report. The ordinary typed
observer remained unchanged. No simultaneous or provider-side guarantee.

**R1 · Partial · Cancellation review.** Linux debug `5734dcd2dec3`,
34 transfer and three adapter tests, Clippy and Dylint. A pinned Cancel
refused later progress, changed retirement and conflicting repair options.
A new review could release interrupted retirement bytes. Publication
remained intact. This binds a local staging observation, not ownership.

**R1 · Partial · Transfer repair offsets.** Linux debug `68ab15ce5c4a`,
33 transfer tests, three CLI adapter tests, Clippy and Dylint. Moving
damage either way between equal chunks after admission, or damaging a
previously reusable partial prefix, refused the new write. No independent
device or cross-host writer guarantee.

**W4 · Partial · Preset tool report.** Linux debug `553bba327243`.
Nine focused Rust tests, Clippy and Dylint passed. `rust-entry-exit.py`
checked mixed slot absence, broken pins, successful and headless entries,
redaction and active-run refusal. The on-disk executable later timed out
at 15 s on `exact-held` entry status. The full drill passed with identical
bytes on tmpfs and unchanged deadlines. Cause unknown; not a disk pass.

**W4 · Partial · Launch-tool warnings.** Linux debug `838d248e05a8`.
`rust-entry-exit.py` refused an unstaged Gents preset while its default
Pi slot was healthy, then reported default slot and object loss in Plan,
Status and the plain Next open view. A live run skipped cold checks.
Optional model and native selection regressions, Clippy and Dylint passed.
No provider access or model credentials were tested.

**W4/D2 · Partial · Missing staged executables.** Linux debug
`67e0f3d23ea9`, `rust-entry-exit.py`, Clippy and Dylint. Withholding
a staged object or descriptor blocked a Process command before Open
capture or claim. A shell worked with the slot absent; restoring it
allowed the untouched command to exit successfully. Losing an object
while running blocked both separate and successor shells without
expiring the primary's Open point. Arbitrary program launch failures
after a claim still require operator review. No VM change.

**X4 · Partial · Named placement records.** Linux placement debug
`c0dffec3236c`, 18 scoped protocol and recovery tests, Clippy and Dylint.
Positional lease fields could not reserve a worker or reopen its journal.
Unnamed and incomplete decisions failed before commit and during replay.
This tests the lab protocol locally, not a new guest pair or physical failover.

**W4 · Partial · Explicit staged commands.** Linux debug `137dea8b8056`,
six `groups` readiness and four `adapter` group tests, Clippy and Dylint.
Withholding the tool blocked a repeated-separator path. Directory syntax
failed even with a healthy tool. An argument did not create a dependency.
This is a stopped observation, not a probe of general command execution.

**I3/I4 · Partial · Managed source recovery.** Linux Process debug
`a215288ba619`, scoped `qualify.recover_source`, offline Gents rc8 and
BWF JS. After deleting the disposable author and recipient registry
and staged copy, the manual checkpoint yielded the envelope pinned
`9823f102bbde…`. Wrong pin and old issuer evidence were refused. A new
build reproduced the source and −6 result from −3. No whole-node,
simultaneous multi-store or separate-machine recovery claim.

**I3 · Partial · Gents deployment rollback.** Linux Process debug
`a215288ba619`, Gents rc8, offline `qualify.py --number -3 --rounds 1`.
Five independent installed-plugin invocations on 11 reported 22 → 22 →
33 → 33 → 22 across build, install, source restoration and redeployment.
The old approval failed and a cold read confirmed the final receipt.
No wiring, remote deployment, inference or application-data rollback.

**I3/I4 · Partial · Local install-only drift.** Gents rc8 in disposable
Process Drafts on Linux debug `a215288ba619`, offline `qualify.py
--number -3 --rounds 1`. The previous preview failed after a rebuild.
A fresh preview installed `node/bayapp` without moving pins. The earlier
uninstalled workflow failed before changing the data Draft. The same
installation receipt, reference and digests survived restart. Build
linkage was verified on the install response, not inferred from the
shorter persisted summary. No wiring, rollback or model run here.

**I1/I4 · Partial · Gents build continuity.** Offline Linux Process debug
`a215288ba619`, Gents rc8, `qualify.py --number -3 --rounds 1`.
Four managed calls and four build observations yielded −6 and one
verified checkpoint. A failed revision followed by rebuilding the original
source changed the receipt. The earlier approval failed before downloading
the input, writing the result or recording a workflow intent. Installation
variants were synthetic header checks, not a live install. No inference
or simultaneous cross-store snapshot.

**I2/R1 · Partial · Lost checkout receipt.** Standalone Linux debug
`de91bc96bf36`, seven profile cases. Compare matched the independently
pinned Repository and Workspace fixtures after source removal for both
Git formats. A changed index, missing selected tag, changed ignored file
and raw non-UTF-8 selected extra beside a lossy decoy were detected in
scope. This is selection equality, not whole-checkout or ownership proof.

**I2/R1 · Partial · Git profile publication.** Linux standalone debug
`5bedd6820afe`, six profile tests including independent vectors, plus
two publication tests under a long temporary path. A real directory
sync failure after rename preserved the first destination and refused
replacement. Staging handled dangling links and rejected a socket.
This was not a power-loss or concurrent-writer drill.

**D2/W4 · Partial · Offline controller cleanup.** Linux debug
`a215288ba619`, six Draft cases, `rust-approvals.py` and `rust-stop-race.py`
passed. A private PTY showed the exact `stop --reconcile` command for
a closed socket. Repeating cleanup retired nothing. An active successor
kept its original scope; four custody markers blocked cleanup. History
and pending preferences stayed independent. No guest repair or power-loss
durability claim.

**W3/W7 · Partial · Stopped dependency windows.** Linux debug
`4d9526573d62`, four client and three CLI tests plus `rust-routes.py
--runtime` passed. A five-minute saved grant qualified at zero and
30 seconds, not at one hour or one day. Ordinary readers could not
request timed results; mismatched durations and impossible totals
failed. No service request or reservation was made.

**W3/W7 · Partial · Stopped service preflight.** Linux debug
`a1a0c0d33ad7`, two Draft tests, one observer test and `rust-routes.py`
passed. Four damaged endpoint names independently blocked plain and
time-window checks even with eligible saved grants. The scoped reader
returned no counters during recovery; withdrawal still succeeded.
No live service request or hosted account qualification.

**D5/W4 · Partial · Copied Git metadata.** Linux debug `6be7d49f565a`,
two parser and four CLI cases. The group reported an equal-size replacement
with the same fixed mtime that ordinary `git diff --quiet` missed with
minimal stat checks. Replacing a link with identical target text flagged
review in the library, desktop snapshot and signed observation without
changing the index or settings. These local checks do not verify a remote
or qualify guest filesystems.

**D2 · Partial · Endpoint-only emergency recovery.** Linux Process debug
`28c66eea9199`, six Draft cases and `rust-approvals.py` passed. A malformed
later entry left the earlier socket intact. Targeted and registry-wide
shutdown reported socket cleanup separately from inactive or abandoned
scope outcomes. Repeating after cleanup made no save. No claim of
atomic multi-file deletion or recovery of a prior missing checkpoint.

**X4 · Partial · Worker heartbeat admission.** Linux placement lab debug
`d5905fce9750`, twelve worker and coordinator cases passed. The worker
denied dispatch after reservation alone, a mismatched heartbeat and
retirement followed by another reservation. SIGKILL before and after
heartbeat left neither epoch executable on restart. An admitted result
remained cached on duplicate dispatch. No guest pair or device transfer
was run for this build.

**D2/W4 · Partial · Interrupted controller indicators.** Linux Process
debug `cb1b518d6141`, four Draft and two adapter cases, `rust-approvals.py`,
`rust-resources.py` and `rust-stop-race.py` passed. All four dangling
endpoint types withheld Git and stopped status. A real abandoned control
socket still allowed interactive cancellation of cold Open before cleanup
or adoption. The fixture creates private preferences independent of the
invoker's umask. No delegated memory reading or packaged-host verdict.

**R1/R3 · Partial · Unsettled group members.** Linux debug
`24b9f598fd7f`, four group and three adapter cases. Dangling endpoint
links blocked readiness and backup, including a previously reviewed
confirmation. A batch metrics marker blocked that member's export
observation only. Source comparison left a listening batch socket
untouched; restored comparison preserved a dangling broker link.
No group writer transfer or independent-machine qualification.

**W3/W7 · Partial · Fixed service lifetime for host readers.** Linux
Process debug `24e26a62cbd1`, three requirements tests and
`rust-routes.py --runtime` passed. Separate negotiation rejected an
ordinary reader on a timed pipe and vice versa. Explicit zero, five
minutes, one hour and one day returned required counts only. Removing a
required binding changed the reading; a shorter optional lease did not.
Both pipes refused the replacement run. No provider probe or real login.

**D2 · Partial · Stop review and recovery key.** Linux Process debug
`9968f2997f16`, `rust-grace.py` and `rust-console.py --stop-review` passed.
The preview's run UUID matched the live terminal census and recovered
the reviewed Stop. After restart, the old approval failed even with
identical client counts. A fresh Checkpoint & Stop confirmed separately.
This did not test mixed supervisor versions.

**D2 · Partial · Inspect Stop after losing a terminal.** Linux Process
debug `7cfe8584d507`, `rust-grace.py` and `rust-stop-race.py` passed.
`stop --receipt RUN_UUID` distinguished explicit, automatic and no-save
completion. Live and superseded runs, pending transfer, missing ticket,
disabled timer reason, replacement checkpoint and emergency shutdown
did not confirm. Lost-response races retained a later edit and produced
no duplicate Stop. Not a private-kernel receipt or release qualification.

**D2/D5 · Partial · Save and Stop failures after disconnect.** Linux
Process debug `fe201d8540f9`, six supervisor tests, `rust-grace.py`,
`rust-console.py --stop-review` and `rust-resources.py` passed. A manual
capture failure held zero-grace shutdown through shell exit. A new save
cleared that warning but not an earlier failed operator Stop. Budget
repair and private-home flush retry produced one Stop each. Writer,
Watch, handoff and occupancy checks passed. The post-save cleanup
admission fence was unit-tested, not a kernel drain failure injection.
Resource readings did not include delegated memory accounting.

**D5/W4 · Partial · Case-sensitive Git observation.** Linux Process
Draft debug `fc9bbf29b35f`, two parser, three Draft and one group Git
test passed. With `core.ignoreCase=true` and an untracked cache, a
second spelling required review; a case-only rename counted two paths.
Restoring the original name cleared review. Index and config bytes
were unchanged by the probes. This tests case-sensitive storage, not
the outstanding Btrfs exchange control or a packaged host.

**I1 · Partial · Cancel a pending Gents turn.** Offline Gents rc8,
Linux debug `c706980cafc7`, `qualify.py --number -3 --rounds 1` passed.
A separate pipe cancelled a live conversation before accepting Write
and, separately, before accepting Save. The original channel stayed
open until the final receipt. Both cold restarts retained identity and
build receipt. Only the previously accepted file survived; no new data
checkpoint was made. This does not interrupt an executing filesystem
commit or a remote model.

**I1 · Partial · Read-only effect reconciliation.** Offline Gents rc8,
Linux debug `c706980cafc7`, `qualify.py --number -3 --rounds 1` passed.
A separate driver dropped the checkpoint reply and exited. Its parent
recovered both operation identities from a private intent and verified
the exact receipts, predecessor, new checkpoint and working files
before testing replay. An incomplete pair, torn intent, changed input,
substituted pin, missing parent, edited output and later save all
prevented confirmation. This is not resumption or plugin acknowledgment.

**I1/W7 · Partial · Working inventory guard.** Linux debug
`c706980cafc7`, seven transfer tests, five adapter tests and the offline
Gents rc8 qualification passed. A same-length input change prevented
output creation. An unexpected empty directory prevented Save without
removing the output. A fresh empty inventory against a populated Draft
returned stale with no operation directory, data or receipt. Exact
post-disconnect replay and a new four-call session succeeded. No
concurrent non-Bay host writers or remote nodes were involved.

**I1/W7 · Partial · Conditional Gents effects.** Linux debug
`cdddab34909a`, five adapter tests and offline Gents rc8
`tools/programmable/qualify.py --number -3 --rounds 1` passed with
the approved Gents and lab BWF binaries. Four resident calls returned
`-6` and an independently checked save. Stale reads, writes and saves,
missing manifest, changed pins, lost reply and exact replay were
exercised. The guard covers committed heads, not unsaved edits. This
was deterministic local tooling, not an independent model evaluation.

**I2 · Partial · Git checkout entry budget.** Linux lab debug
`7b9fe29688e8`, six profile tests passed including the independent
reader. A zero-byte Repository required seven working entries; the
Workspace needed five after deletions and adding a link. Both exact
limits succeeded together; lower entry limits refused publication.
An all-deleted Workspace restored at zero entries. This excludes Git
metadata and temporary storage; it is not a filesystem reservation.

**W1/W5 · Partial · Conversation privacy overrides.** Linux debug
`3a18e70d7da1`, 12 configuration and nine CLI tests passed. A Pi
proposal with a missing journal distinguished configured capture from
actual saved content. Inherited note exclusions, disabled capture,
shell entry and a fallback requiring plaintext were checked without
changing the active lock. Mixed OMP/Pi verification and encrypted
session recovery passed on local fixtures, not a model-backed run.

**W1 · Partial · Individual shutdown overrides.** Linux debug
`181e7a7c7458`, 12 configuration and four Draft CLI tests passed.
Removing a 90-second override exposed an inherited explicit zero, not
the Gentrix preset. Keep, guest-managed shutdown, an invalid fallback
and independent idle and detach policies remained distinguishable.
The approved lock did not change. These are previews, not timer runs.

**W3 · Partial · Required lifetime on the running listener.** Linux
debug `4f6c88de7194`, eight broker/CLI checks and both `rust-routes.py`
modes passed. A one-hour required fetch passed a 30-minute preflight
despite a five-minute optional model lease. Both clocks had to outlast
the window. Old replies, replaced credentials, revoked grants and a new
run could not satisfy a pinned check. The header access watch stayed
quiet until its positive control. No provider or model call.

**W4 · Partial · Git executable changes.** Linux debug `5585b26d3053`,
two parser tests, three Draft Git tests and the group Git review passed.
With `core.fileMode=false`, adding or removing the owner execute bit
required review even at zero commits ahead. Restoring the original mode
cleared the warning. The probe left the Git index and configuration
byte-identical. No remote fetch or VM status claim.

**D4 · Partial · Workspace labels after terminal reset.** Linux debug
`a5d7a843c304`, ten title and screen tests plus `rust-entry-exit.py`.
The writer and Watch PTYs received distinct labels immediately after
`ESC c`. A split reset removed the cached activity glyph on warm repaint;
the next application title supplied a fresh glyph. These checks observe
the terminal stream, not the visible tab of a particular multiplexer.

**W5 · Partial · Inherited checkpoint lookup.** Linux debug
`d0b8e9be2cd2`, Draft paired recovery and Live private fork tests
passed. After replacing the registry and source folder, the fork
reported the same retained and expired records. Cross-history `origin`,
unknown points, busy stores and interrupted capture or restore refused.
Damaged saved bytes failed verification without rewriting the retention
record. This was local recovery, not an independent device transfer.

**X4 · Partial · Late result reconciliation.** Linux placement lab
`a73214708bf0`, four coordinator tests, build, Clippy and Dylint passed.
An undispatched task made no inspection request. Wrong answers, job or
epoch stopped after inspection, before retirement or reissue. Valid late
evidence still allowed explicit retirement but never a commit. Local
protocol tests only, not a fresh VM pair or independent-host run.

**R3 · Partial · Redacted transition reports.** Linux debug
`82b31a565987`, `draft::transition_receipts` and
`draft::mode_switch_preserves`. Draft → Live → Draft retained its
mode effects without printing the workspace ID, private backup location
or pins. Unknown receipt fields were not copied and invalid records
produced no JSON. Full receipts still matched after archive removal.
No VM cutover or rollback availability claim.

**W3 · Partial · Deadlines by operation.** Linux debug `af6853d27762`,
`rust-routes.py` and `draft::account_grants_bind_each_workspace_to_one_private_operation_and_revision`.
Separate model, package, Git fetch and Git push deadlines matched the
saved routes. Withheld grants stayed visible, selectors did not expose
account names, and an unreadable policy still made an empty match
incomplete. No live provider or desktop notification was required.

**W5 · Partial · Conversation coverage after expiry.** Linux debug
`4193194b264a`, `bay-history` legacy session expiry, `bay-cli` draft
tests `managed_key_continuity`, `protection_moves`, `latest_summary`
and `rust-grace.py` with a disposable registry. A collected Pi save
still reported recorded coverage without its key, the next incomplete
save and expired files-only Beginning reported false, and legacy
coverage stayed unknown. No expired content was restored.

**X2 · Partial · Signed head by observation time.** Linux debug
`b2e86a23b562`. Seven `bay-catalog` lookup/time cases, CLI
`observation_anchor` and `private_defra_scoped_projection` with local
DefraDB.rs `007a34a31f28`. Tied timestamps selected the last sequence;
an earlier cutoff with no observation, a reversed clock and a damaged
suffix refused. The local and projected anchors agreed. This checks
a recorded prefix, not incident time accuracy or remote custody.

**BAY-20 · Partial · Next open comparison.** Linux debug `db1258622b62`,
`rust-palette.py` → `file_comparisons`, `mixed_history`, `narrow_recovery`.
Compared current Draft files with the displayed paired save and Beginning.
The journal shortcut remained independent. A busy index withheld both
actions. At 60×12 a new Host-only save invalidated the earlier preview;
the refreshed comparison refused rather than choosing an older save.
No model requests, attribution or evidence of a successful turn.

**W2 · Partial · Follower revision review.** Linux debug `4d076dab564c`,
`draft::group_review_covers_only_the_exact_approved_data_revision_and_recipients`.
Three opted-in followers on two different revisions showed the right
source and target per UUID. An individual and a pinned Bay were counted
separately from the eligible set. No Review ID when all five were
excluded. Profile and tracked-file approvals remained distinct.
This covers local managed text, not group activation of executable tools.

**W4/W5 · Partial · History file comparison.** Linux debug `b89e50e6a6c5`,
`rust-palette.py` → `file_comparisons` and `narrow_recovery`. Verified
the selected file against current Live and Draft work, both saved sides
and both parent directions. A stale tree, unchanged path, queued input
and cancellation revealed no file text. A removed line wrapping onto
`+secret` stayed marked as a continuation after resize and search.
Read-only comparisons stayed separate from Restore at 60, 78 and 80
columns. No independent release or other terminal platform credit.

**BAY-25 · Partial · expiry wrapping.** Linux debug `6c2cceb685b2`,
`rust-palette.py` → `encrypted_expiry`. Both shared Drafts kept the
full expiring checkpoint ID and `(encrypted session)` together as intact
units at 80×24, 60×24 and 100×24. Cancellation left history and both
trees unchanged. Synthetic selected Pi journals, no harness or inference.
Mixed History, guided Resolve and narrow exchange PTYs also passed.
Independent confirmation against a new release remains separate.

**W5/D2 · Partial · explicit file diffs.** Linux debug `04bdb85ecaa9`,
four history and eleven CLI cases. Compared the selected current bytes
against a retained point in both directions and compared saved Host,
Draft, immediate parent and inherited paired files offline. Checked empty
additions, deletion, bounded truncation, escape handling, binary
withholding, 64 KiB and one byte over, Git metadata, aliases, option-like
names, pending custody and no plaintext in the serialized metadata report.
No Restore, Apply or viewer was involved.

**W5 · Partial · comparison metadata.** Linux debug `856826f58273`,
ten CLI and five history cases. A same-length binary edit with the
original timestamp restored appeared under both hardlink names, including
in an exact-parent comparison. Mode-only changes, directory replacement,
linked names and withheld targets remained distinct. Reset rejected a
dangling alias in a rolling inventory before comparison.

**D2/W5 · Partial · scoped file comparisons.** Linux debug `077dc6ab1a21`,
seven CLI cases and four history cases. Current files in both directions,
retained points, paired trees, exact parents and offline ancestry support
one inventory path. Covered deletion, replacement by a file, symlink
aliases, option-like names, holds and rejection of filtered listings as
Restore approvals. This filters the display, not the verification cost.

**W3/W4 · Partial · Service routes after outside Start and Stop.**
Linux debug `9c608860ea14`, seven access tests and both `rust-routes.py`
modes. In disposable PTYs the same selected workspace showed a new live
lease after external Start and next-start eligibility after external Stop.
A busy workspace with no verified run reported unknown. The synthetic
listener drill checked rotation and replacement without model traffic.

**W1/W4 · Partial · enrollment directory.** Linux debug `f5576f33e580`,
10 enrollment/inventory tests and `rust-entry-exit.py`: explicitly selected
Live and inherited Draft subdirectories reached the expected command in real
Process terminals. Missing and linked directories blocked cold launch
without a claim or Open checkpoint; warm rejoin survived a directory move.
Changing the directory invalidated confirmation. Beginning covered the
whole project. Not a guest launch or independent pilot result.

**X2 · Evidence by time (Partial).** Linux debug `6be23d99de81`,
private native DefraDB.rs fixture `007a34a31f28`. Seven catalog cases
and two CLI cases exercised inclusive timestamps, ties, reversed clock,
missing evidence, later contradictions and sequence compatibility.
`private_defra_scoped_projection` refused a time-bounded checkpoint
lookup on stale projection and matched local evidence after replay.
CLI and catalog Clippy/Dylint passed. Isolated local service and synthetic
records only, not remote device custody or proof of present access.

**W3/W4 · First required expiry (Partial).** Linux debug `d6ea1b9ea091`.
Plan, Status and Next open agreed on the required grant's UTC expiry.
Optional earlier grants did not shorten the estimate. Cold contention,
changed settings, startup, withheld access and live runs suppressed it.
Seven access tests, three Draft cases, route PTYs and active supervisor
drills (`rust-routes.py` with and without `--runtime`), Clippy and Dylint
passed. No provider call, credential release or guarantee of future use.

**W3 · Required grant lifetime (Partial).** Linux debug `52ec31304a6a`.
Three unit and three Draft tests covered cutoff equality and adjacent
seconds, held and changed settings, silent checks, a five-minute local
grant against shorter and longer windows, invalid durations and offline
empty requirements. CLI Clippy and Dylint passed. The check reads host
metadata only; no provider contact or promise of future availability.

**D2 · Read-only comparison custody (Partial).** Linux debug `b789e707a0e0`.
Both CLI directions refused regular pending records and dangling markers
for transfers, settings, guest custody, checkpoint capture, Restore,
migration or a running scope. The tests checked marker preservation,
current-file direction and saved comparisons without a Live folder.
Six Draft tests, one dispatch regression, Clippy and Dylint passed.

**BAY-20 · Changes since a save (Partial).** Linux debug `5e9bc73fb56d`.
A selected save compared forward to stopped files in 60×12 Live and
78×12 Draft History. CLI checks matched inverse digests and changed
paths against the Restore direction. Host-only coverage, a missing Live
original, pending capture, transfer and settings markers, and changing
approved generation refused inspection. The dedicated stale-selection
test, focused Draft tests, palette PTYs and CLI/history Clippy and
Dylint passed. No inference about a specific writer or successful turn.

**D0/D2 · Link diagnostics (Partial).** Linux debug `75d25bad47a1`.
Focused capture and Draft tests covered absolute, cyclic, indirect,
hard-linked and non-UTF-8 symlink targets plus an external hard link.
A newline in a link name was escaped without exposing the target.
Rejected enrollment left the folder reusable; a failed save kept the
previous list. After removing the fixture link, Save and Verify all
succeeded. Enrollment PTYs and CLI/history Clippy and Dylint passed.
This does not add support for copying external links.

**D2/W5 · Saved Host parent (Partial).** Linux debug `2419446efa61`.
Compared adjacent Host and Paired points after removal of the current
host and from offline fork ancestry. Workspace comparisons exposed
changed sealed references; Host comparisons omitted them. Missing sides,
Beginning and expired parents did not fall through to another save.
Two capture tests, five Draft cases, the 78×12 History comparison in
`rust-palette.py`, Clippy and Dylint passed. This inspects retained
snapshots, not current host drift or authorship.

**D5 · Reopen a specific review (Partial).** Linux debug `a6f0bcc06153`.
The transfer PTY and staging drills reopened Apply, Absorb, saved
Keep both and Undo with the original ID and timestamp. A change
outside the visible page blocked review. Wrong direction, conflicting
selectors, committed and out-of-time plans, missing checkpoint policy
and retention drift refused. Restoring original bytes alone did not
restore the reviewed modification time; use a fresh preview after edits.
Passed 30 reconciliation and 17 selected Draft/shared tests, 16 syscall
cuts and both crates' Clippy and Dylint. No extension of review lifetime.

**W4 · Preset working folders (Partial).** Linux debug `5fc67d9c5c8c`.
`rust-entry-exit.py` moved a named working directory, then replaced it
with a symlink. The CLI and picker blocked shell and command presets
without exposing arguments or paths, creating an Open checkpoint or
claiming the command. Restoration recovered readiness. An active run
refused inspection. The entry lifecycle drill, five focused Draft
tests, Clippy and Dylint passed. Not a preflight of VM presets.

**W4/X1 · Local reference comparison (Partial).** Linux debug
`a4319841c558`. In the palette PTY an incoming reference matched one
save and differed from another despite an absent working file. A missing
saved file returned no decision. Cancellation and comparisons left the
sender view and local checkpoint list unchanged; no file, path, hash
or contents appeared in the result. Separate receipt still worked.
Four focused peer tests and CLI/peer Clippy and Dylint passed.

**X1 · Receiving build inputs (Partial).** Linux debug `6fa4317de5ef`.
`rust-peer-crash.py` passed 48 local Draft/Live cases covering ordinary
and automation names, file delivery, change creation, replacement,
deletion, interrupted imports, lost output and Undo. The 20 focused
peer tests include rejecting a pre-warning approval without a write or
receipt, then acknowledging a legacy committed import without replacing
later edits. Peer Clippy and Dylint passed. These are local channels,
not independent device or remote transport evidence.

**D5 · Keep both (Partial).** Linux debug `d9fec15083c2`. The last
review warns that builds may include the extra file, even when
bypassing the choice menu. Passed text and JSON staging checks in
both directions and saved Apply, compact and wide exchange PTYs,
focused Keep both tests and both crates' Clippy and Dylint checks.
This is a warning, not detection of particular build rules.

**D5 · Large Undo review (Partial).** Linux debug `c018906c610f`.
`rust-palette.py` selected file 17 through text, JSON and the console,
returned to the first group and cancelled. The final Undo restored
all 17 files. Zero, excessive, maximum unsigned and missing-diff
cases issued no approval. Combining page selection with real Apply
or Undo confirmation IDs failed with and without `--diff`, leaving
receipts and files unchanged. Passed 29 reconciliation cases, 17
selected Draft/shared-exchange cases, exchange PTYs, staging, 16
syscall cuts and per-crate Clippy and Dylint. This does not extend
the per-file content limits or support partial Undo.

**W1/W6 · Project input warnings (Partial).** Linux debug `ad50587c8947`.
Enrollment and migration each reported eight additional automation names
plus an omitted count, without losing nested hook warnings or exposing
file bodies. Apply and Absorb required exact selection for project
agent instructions and `bay.toml`. Passed 29 reconciliation cases,
one migration inventory case, 19 selected Draft cases, the enrollment
PTY drill and separate Clippy and Dylint checks on both crates.
This changes new reviews on main, not the `39787049` artifact above.

**BAY-19 · Shared original during Undo (Partial).** Linux debug
`ea10099efb50`. The palette drill enrolled a sibling after opening
the receipt list. Both directions showed the new sibling and selected
UUID on review, retained the warning after inspection, and left the
neighbor's files untouched. `shared_exchange`, `rust-workspaces.py
--exchange-only`, the ordinary syscall interruption matrix and CLI-only
Clippy and Dylint passed with the shared named diff callback. This is
a review-time advisory, not continuous monitoring of other writers.

**D5 · Inspect Undo in the console (Partial).** Linux debug `68e6fa51ae7e`.
`rust-palette.py` and `rust-workspaces.py --exchange-only` exercised
default content hiding, explicit inspection, cancellation, returning
without confirming, reversed add/delete pairs and paged confirmation.
`rust-exchange-crash.py --syscall` checked the sign and count of pending
replacements after zero, one and two writes in both directions and
their reversals. Journal-only cleanup offered no diff. Both name-cut
variants passed. 29 reconciliation tests (including destination drift
without reissuing approval), eight Draft tests and Clippy passed.
A separate CLI-only Dylint run flagged the anonymous diff callback.
This checks local PTYs, not third-party terminal logging or scrollback.

**D5 · Automation review (Partial).** Linux debug `74a5c7317363`.
`bay-reconcile` exercised 11 non-executable automation names in both
directions. Broad previews issued no approval; exact reviews warned and
transferred only after confirmation. `MakefileGuide.md` remained ordinary.
A stored pre-warning `justfile` fixture exercised both committed Undo
and pending recovery: old confirmations refused, fresh reviews warned.
This is not a binary upgrade drill or complete recognition of custom
automation. Draft exchange tests, real casefold, merged and marked
terminal reviews, Clippy and Dylint passed.

**D5 · Interrupted spelling recovery (Partial).** Linux x86-64 debug
`5a0f865f6d26`. Run `python3 -IB scripts/rust-exchange-crash.py --syscall`
normally, with `--name-cuts sensitive`, then with `--name-cuts casefold`
inside the private tmpfs namespace below. The normal run covered six
forward, six Undo and four recovery cuts. The two extra runs interrupted
Apply, Absorb and their reversals after the first replacement.
Every new alias or changed spelling blocked both an old approval and
a new preview with exit 1 and the specific diagnostic. The pending
receipt and history index stayed intact. Moving the independent file
aside or correcting the spelling allowed fresh recovery in all eight
cases. Also passed both staging modes, exchange PTYs, 27 reconciliation
and eight Draft tests, Clippy and Dylint. No power loss, independent
hardware or frozen controller run.

**D5 · Possible renames (Partial).** Linux debug `87a5871a7012`.
`rust-palette.py` verified selected matching bytes and modes in both
directions, an omitted path, changed permissions, repeated content,
cancellation before deletion and reversed links in Undo. Choosing to
delete another identical file changed the final review from a possible
pair to three ambiguous paths. An unscoped dry run still required exact
selection. `rust-workspaces.py --exchange-only`, 27 reconciliation and
eight Draft cases, Clippy and Dylint passed. This is not detection of
renames with edits, an atomic rename or permission to infer a deletion.

**D5 · Conflict continuation (Partial).** Linux debug `f727af402f87`.
`rust-merge.py` followed printed Resolve commands for Apply, Absorb
and saved Apply after the current Draft changed. Each preview retained
its source and direction, addressed one conflict and yielded no write
approval. A two-file review included an apostrophe, leading hyphen,
spaces and shell punctuation. Non-ASCII names showed escaped guidance.
`rust-workspaces.py --exchange-only`, 27 reconciliation and eight Draft
tests, Clippy and Dylint passed. Command parsing used POSIX `shlex`,
not every interactive shell.

**D5 · Review totals (Partial).** Linux debug `7f1cd58176a7`.
`rust-palette.py` checked a four-file review in both directions: one
skipped, one deleted and two replaced. The actual three writes showed
21 bytes staged and 23 for reversal; Undo showed 23 and 21. An edited
Keep both sibling needed no preimage. Saved Apply showed ten bytes
despite a longer current Draft, matching the flat CLI JSON fields.
`rust-workspaces.py --exchange-only`, transfer, interrupted recovery
and filtered Draft tests, Clippy and Dylint passed. Logical payloads
exclude filesystem allocation, journals and any checkpoint costs.

**D5 · Existing entry spelling (Partial).** Linux `7.3.8-1-cachyos`,
debug `c7c50d06e5c2`. In a private mount namespace with the caller's
mapped UID and a fresh tmpfs, run:

```sh
unshare --map-current-user --keep-caps -m --propagation private sh -eu -c '
  mount -t tmpfs -o size=128m,casefold=utf8-12.1.0 tmpfs /tmp
  exec python3 -IB scripts/rust-merge.py --casefold --bay target/debug/bay
'
```

The test set `+F` on empty synthetic roots and proved both spellings
looked up the same inode. Renaming through a third name changed the
actual entry spelling. In both directions a change on either side
blocked fresh review and old confirmation; a renamed target blocked
Merge, Keep both, deletion and Undo. Matching names transferred and
reversed. On case-sensitive storage the distinct aliases blocked Merge
and Keep both even when the proposed output was unused. Two recovery,
25 transfer and eight CLI Draft cases, the exchange and staging drills,
Clippy and Dylint passed. Not a frozen-kit run, other filesystem test
or release qualification. See [the successor hold](#d6--quiet-host-handoff--evaluation-only).

**D5 · Portable creation and deletion (Partial).** Linux debug
`aa159b1129f7`, Rust 1.85.1, Unicode 16. Locked offline
`cargo test -p bay-reconcile --lib --test transfers` passed 26 cases.
`rust-workspaces.py --exchange-only`, `rust-merge.py`, Clippy and Dylint
passed. Composed/decomposed names, `ß`/`SS`, mixed-case ancestors,
non-UTF-8 neighbors, symlink names, batch collisions and aliases created
after preview blocked writes. Saved and current Apply used their own
source. An interrupted deletion stayed pending until the operator moved
the conflicting new file aside; recovery preserved both files. A
source-only case rename did not block a separate destination deletion.
An ordinary exact-path approval cannot name an extra output; Keep both
requires its own reviewed sibling. No new file-scoped grant mechanism.
This changes refusal rules for additions, deletions and recovery in
development, not the frozen D5 results. No claim of atomicity against
external writers or universal filesystem equivalence.

**D5 · Keep both (Partial).** Linux debug `23d2bfcce594`.
`rust-palette.py` exercised Tab from an empty field, extensionless and
nested names, editing without unwanted completion, cancellation, occupied
names, separate confirmation and Undo for Apply and Absorb.
`rust-workspaces.py --exchange-only` covered custom paths, stale target
and saved source. A suggestion is not a reservation or a check for aliases
on another filesystem.

**D5 · Staged conflict labels (Partial).** Linux debug `ba2aceead1c6`.
`python3 -IB scripts/rust-merge.py --bay target/debug/bay` exercised
Apply, Absorb and Apply from a saved Draft while the active file differed.
The private result identified the physical destination, last agreed base
and incoming side, including the point ID. Unresolved markers blocked
transfer. Separate approval wrote the edited result only to the destination.
Stale staging, wrong base, permissions, clean CRLF edits and missing final
newline controls passed, as did 20 `bay-reconcile --test transfers` cases.
The operator still supplies and verifies the agreed base in staging.

**W4b · Short terminal menus (Partial).** Linux debug `2c98f3695c43`.
In a delegated scope the 40×12 Draft PTY showed all five choices. Hover
preview, click focus, premature Enter, paging through the complete Apply
warning and resize to 39 columns followed by Escape left the writer
in place. `rust-workspaces.py --joining` passed the 60×13 Live review
and disabled capacity cases; `rust-entry-exit.py` passed. This does
not establish parity across all multiplexers or terminal emulators.

**D4/W4b · Occupied terminal review (Partial).** Linux debug `c8757d37e50a`.
In a delegated scope, [the console drill](../scripts/rust-console.py)
`live_stop` rejected Watch, Request control and Separate after equal-count
viewer replacement. A continuing viewer, replacement and original writer
saw the correct result when the writer finished the pending command.
The checkpoint index stayed unchanged. Disconnect before the final
newline rejected all three actions; an extra PTY exiting with its client
still connected blocked Separate. Fresh Watch, decline, Live separate
shells, paging, detached-shell rejoin and entry/exit checks passed.

Run the same script with `--previous PATH --previous-sha256 SHA256`
against the earlier Linux debug host `b4949b1a21ef`. Both combinations of
old and new client/supervisor refused the occupied menu with advice to
keep the writer running. The pending command finished in the original
terminal without another viewer, shell, request or checkpoint. This is
not a general downgrade test. Single-operator frozen eligibility stays
unchanged. Shared-terminal use needs matching versions and separate
qualification; the frozen kit does not include this check.

**W3 · Interrupted withdrawal display (Partial).** Linux debug
`dc718a246b1a…`. `python3 -IB scripts/rust-routes.py --bay target/debug/bay`
removed one expired grant normally. In a second review at 100×45, closing
the display after approval and requesting redraw returned exit 1, restored
the input terminal and reported two removals, the UUID and both inspection
commands on separate stderr without private fields. The five unexpired
grants matched the original list. Five access tests, the Draft withdrawal
test, Clippy and Dylint passed. Not evidence of recovery when every output
stream is lost; inspect policy and audit independently.

**D0 · BAY-03 · Nested help (Partial).** Linux debug `14b286de7c39…`.
`cargo test --locked -p bay-cli --test draft operator_guidance`
checked command aliases, key rotation, typos, positional enrollment
and version help with no home, an absent registry and a locked vault.
An inotify watch saw no owner open from help or typos, before or after
binding, and observed the explicit owner query. The delegated
`rust-resources.py --require-memory` drill passed literal `--help`
through `exec` to the batch shell. Clippy and Dylint passed. This is
command discovery, not validation of arbitrary arguments before binding.

**D4/D2 · BAY-06 · Rejoin guidance (Partial).** Linux debug
`dcc2c8f6eac1…`. Repeat the exact-primary and resource drills below
(`rust-console.py --stop-review` and `rust-resources.py --require-memory`).
At 128×38 Next open distinguished the detached primary from a separate
shell and gave neither control. The 80×21 plain plan identified the
detached launch; its command accepted input and detached again. No launch
ID in the busy Exec error. This supersedes the earlier Open suggestion:
Watch a controlled primary or rejoin the exact detached one. CLI tests,
Clippy and Dylint passed. No external multiplexer in this control.

**D3 · BAY-13 · Run-local access (Partial).** Linux debug
`14b0c7662a80…`. In a delegated scope run `scripts/rust-routes.py
--runtime --bay target/debug/bay`. With a staged Pi slot but no harness
launch, Plan, Status and Next open distinguished loaded leases from
saved replacements. Losing a required Git reference left one eligible
model lease and one missing requirement. Withdrawing Git invalidated
both live leases. A malformed scope yielded unknown. The observer
didn't read the synthetic header (inotify positive control) or change
the audit. Restart loaded the replacement. The offline OMP drill below
checked the run epoch before and after writer loss with 43,646 redraw
bytes. No provider call or inference. Focused CLI and adapter tests,
Clippy and Dylint passed.

**D3/D4 · BAY-17 · Warm selection (Partial).** Linux debug
`11d04e4772a0…`. Delegated `scripts/rust-console.py --stop-review`
used a Process shell, synthetic Pi selection and missing journal. Plan,
Status and Next open (116×44) identified the last selection without
predicting resume. Ordinary Plan omitted it, a transfer hold withheld
it, and Stop reported the missing journal. `scripts/rust-stalled.py`
with `--omp` pointing to offline OMP `91383cac9bee…` reported the
same committed selection before and after disconnect at 100×30
(43,042 drained bytes), without submitting input. Both scripts used
`--bay target/debug/bay`. Eight dashboard, four Draft tests including
the cold Pi switch, the stopped mixed-history PTY, Clippy and Dylint
passed. No live Pi process or model-backed `/new` in this drill.

**D4 · Exact primary rejoin (Partial).** Linux debug `3311de8a677c…`.
Under delegated scopes run `scripts/rust-console.py --stop-review` and
`scripts/rust-entry-exit.py`, each with `--bay target/debug/bay`.
Real Process PTYs refused a stale settings digest, held custody,
extra shell UUID, malformed request, controlled writer, replacement
in the same run, empty supervisor and stopped workspace. Rejoining
the detached original preserved its launch UUID. A successful one-shot
created no automatic shell and allowed an immediate explicit one.
Held output retained exit 13. Both wrote the marker once and captured
the reattach point. Stop and receipt checks passed in disposable roots.
This does not qualify native agent streaming or VM reattachment.

**D2 · BAY-06 / W4c · Busy commands (Partial).** Linux debug
`fe2cf7bacaba…`. Run `scripts/bay-delegate --memory-max 2G -- python3
-IBu scripts/rust-resources.py --bay target/debug/bay --require-memory`.
A competing Exec never created its marker. A controlled or detached
primary offered Open and Stop review, a headless run offered inspection,
and a batch offered its own recovery report. Replacing the scope or
filling either local observer queue prevented confirmation. Neither
blocked admission nor stale data started a command or removed custody.
Batch completion and emergency interruption stayed distinct.
The 2 GiB ceiling covered the whole fixture, not individual workspaces.
This tests queue admission, not a general latency bound.

**W4c · Concurrent inspectors and batch identity (Partial).** Linux
debug `84635ca1de8c…` and `e65cd47f9db0…`, same command. At 50×8 a
scrolled frozen reading kept its stale label and age while an 80×21
inspector followed the same run. Two live refreshes cost zero *recorded*
ticks for supervisor and both viewers at 100 Hz, not proof of zero cost.
The plain console and JSON matched the batch epoch; a substituted record
gave no confirmation. Four adapter and three export controls passed.
Not a desktop or VM measurement.

**X1 · Local message disclosure (Partial).** Linux debug `adb503fcdbce…`.
The `peer_queue` case in `scripts/rust-palette.py` used a 106×24 PTY.
Esc and Y on Release kept the offer private; S staged it. The recipient
could inspect escaped content without consuming it. `scripts/rust-operator.py`
with `--bay target/debug/bay` refused signed Release in the console,
including a signer installed during review, without printing a challenge
or plan ID. Signed CLI release passed. All 82 ordinary `bay-peers` tests,
the separate real PINC/Vera pair, five CLI controls and both crates'
Clippy and Dylint passed. No cross-device release from the console.

**R3 · Pre-migration inspection (Partial).** Linux debug `8f3ec8bcecd7…`.
The `bay-cli` Draft tests filtered by `migration_check`,
`settings_explanations_leave`, `mode_switch_preserves` and
`held_exchanges_preserve` passed. Invalid local edits and saved grants
appeared together without exposing candidate text. Recovery markers
remained untouched. `scripts/rust-wip-publish.py --bay target/debug/bay`
checked ready, paused, disabled and damaged schedules on both Git object
formats. This does not verify the target or substitute for cutover.

**D4 · BAY-11 · Stalled native OMP writer (Partial).** Linux debug
`12c2f7b0df5e…`, OMP `91383cac9bee…`. In a delegated scope with pyte,
run `python3 -IBu scripts/rust-stalled.py --bay target/debug/bay --omp /trusted/omp`.
On a private offline Process Draft at 100×30, Watch drained 42,615
redraw bytes. The primary and Watch survived; the stalled writer lost
its lease with output still unread. A suffix entered after the last
read distinguished the current composer from an earlier repaint.
Rejoin matched the Watch text grid and cursor position and visibility.
Continued typing appeared once, with one model label and an exact editor
row. Stop left Beginning and one Stop point; no discovered journal had
the unsent marker. Without `--omp` the shell fan-out case passed in
0.296 s to the final reference marker. This used Bay's terminal sockets,
not an external emulator, inference or the frozen release candidate.

**W3 · Expired routes (Partial).** At `1b2ea28`,
`scripts/rust-routes.py` in a private registry exercised narrow, plain
and full-size reviews. Queued approval, cancellation and changed policy
did not withdraw grants. Fresh confirmation removed one expired grant
and kept five unexpired grants on disk. Cleanup can interrupt **all**
active routes. Five access tests and two CLI controls passed.

**R3 · Comparing resource requirements (Partial).** At `46cb134`,
three guest/admission and seven CLI migration and settings checks passed.
The private terminal drill compared the VM budget with the CLI on a
cold fixture. This did not launch a new guest or qualify capacity.

**W5 · Destination-aware extraction (Partial).** Linux debug
`d109e76c1456`, binary `f258e39e0b4a…`. The `history_extract` and
`narrow_recovery` drills in `scripts/rust-palette.py` passed. At 100×18
the paired byte estimate matched the CLI dry run. One host file required
six inodes with reserve; extracting both one-file trees required nine.
Changing Beginning before preview suppressed both the forecast and the
confirmation. Changing it after preview refused publication. At 60×12
focus loss and queued approval cancelled. Nine CLI tests passed.
At `9dbaa9f326cb`, local and inherited previews refused unsettled
history without consuming recovery markers. At `84daf9396f2c`, five
disk tests, fourteen capture tests and three CLI tests passed. Exact
byte and inode boundaries used synthetic capacity, not a full host disk.

**W4d · Check a registered pane (Partial).** Linux debug `716d8e1477ad`,
binary `57458b427cb3…`. Private `scripts/rust-herdr.py`,
`scripts/rust-tmux.py` and `scripts/rust-zellij.py` runs passed.
After a lost Herdr reply, `@` showed the new registration while the
original pane stayed focused. The two external servers kept their
active window or tab through palette inspection, then changed focus
on explicit confirmation. A Zellij registration does not prove the
presenter's current tab. No personal server or Gentrix session used.

**R2 · Promotion forecast (Partial).** Linux debug `4977a0fda56e`.
The `trial_marker_failure` and `trial_discard_requires` cases in
`bay-cli`'s `draft` test passed. Two independent copies and a hard-link
alias counted as two working files and one Beginning object. The prior
approval refused the changed tree. Not a physical allocation measurement.

**X1 · Local inbox (Partial).** Linux debug `b1314e16f93a`.
The 106×24 `peer_queue` drill in `scripts/rust-palette.py` checked
cancellation before and after disclosure, escaped controls, confirmed
receipt and unchanged sender status. Thirty-two peer tests and two
CLI file tests passed. The extra `private_pair_requires_real_vera_and_pinc`
test refused local inbox access to a bridged message without Vera,
then received through the normal path after restoring the helper.
Not a distributed delivery or remote authorization qualification.

**D2 · BAY-23 · Orphaned recovery notes (Partial).** Linux debug
`dc66ab935fd9…`. Put an unrelated recovered note at the proposed
conversation ID after a note-free preview. Both another preview and
confirmation refused. Preserving it elsewhere allowed the import.
Putting it back invalidated comparison without altering the note,
source journal or selection. Symlinked parents refused. Passed 19
snapshot tests, 13 CLI tests including parallel imports, Clippy and
Dylint. This does not remove or reconstruct interrupted imports.

**D4 · BAY-20 · Sibling branches (Partial).** Linux debug `7dcde356bf36…`.
`cargo test --locked -p bay-cli --test draft mixed_harness_verification`
passed with synthetic Pi and OMP records. A prediction on an aborted
branch followed a successful sibling. Verify, saved Browse, Restore
preview, Inspect and Compare Import all reported `aborted`. The restored
journal matched the original except for the header UUID, including the
partial reply and both branches. The original selection stayed put.
Clippy and Dylint passed. No live provider or harness execution.

**W4e · Clock corrections (Partial).** Linux WebKit `9fe320ac84a1…`
and Iced `54cd499e2ace…` showed Stale on a minute-old frame, Watching
on a current update and Disconnected on EOF. Both passed the private
Xvfb watch drill including reordering, removal, return and keyboard
selection. Three model tests, Clippy and Dylint passed. Clock reversal
was simulated in the model; no host clock changes.

**R1 · Paged repair inventory (Partial).** Linux debug `f01be6ee986b…`.
29 transfer tests and three adapter tests passed, plus Clippy and
Dylint. Continued past 32 gaps, clipped a partial range and checked
whole-copy totals through an empty page. Begin rejected Resume-only
modes before creating a journal or destination. No remote transport
or independent disk test.

**X4 · Control deadlines (Partial).** Linux placement lab
`e83a62d04050…`. Withhold each of five retirement replies or seven
revocation replies in turn. Each exchange timed out without advancing
the epoch or losing the accepted grade. Independent watchdogs bounded
the drill. All 16 tests, Clippy, Dylint and the lab build passed. No new
PINC or independent-device run.

**X2 · Historical evidence by sequence (Partial).** Linux debug
`3c79706ec7a6…`. Twelve catalog tests and four CLI tests covered
cutoffs, absent evidence, later conflicts and unbounded replies.
The isolated native DefraDB projection agreed on an earlier identity
after replay, refused a later staging observation at that cutoff and
refused the historical lookup after a newer local-only observation.
Clippy and Dylint passed. One host, no distributed ownership proof.

**X1 · Decline previews (Partial).** Linux debug `935dc3496634…`.
Four peer tests exercised role checks, all argument prefixes of both
flag-first previews, and private closure outcomes. The queue PTY copied
both directions at 40 columns, including a checkpoint reference and
change set. No payload or file path appeared. Clippy and Dylint passed.
Local offers only, not cross-device recall.

**W7 · Staged tool observer (Partial).** Linux debug `54392794dfc6…`.
The typed reader rejected stale and inconsistent counters. Two adapter
tests passed, including missing and damaged objects, contention, wrong
identity, unexpected input, unsupported calls and empty refusal frames
during a transfer hold. Clippy and Dylint passed for both crates.
No tool launched. A digest match does not establish publisher trust.

**W4 · Membership commands (Partial).** Linux debug `c1df8577b275…`.
The group PTY checked plain output and copied the tool command from a
40-column pager. Both Git and tool commands resolved to the reviewed
UUID, revision and two members. Two CLI tests, Clippy and Dylint passed.

**W2 · Group tool inspection (Partial).** Linux debug `4b1ed8e0250b…`.
Two selected Bays reported a shared executable, then its absence. A bad
unselected descriptor did not block them. A missing member, a held
workspace lock and synthetic full VM settings produced incomplete
reports rather than clean bills of health. Four focused tests, separate
CLI checks, Clippy and Dylint passed. No guest image or publisher check.

**W4 · Frequency picker (Partial).** Linux debug `6f9940a87177…`.
Seven History PTYs covered cancel, stale confirmation, CLI review-ID
parity, Balanced adoption without a new point, the 60-column Storage
menu and Frequent refusal with implicit Handoff in synthetic microVM
settings. No guest boot. Two settings tests, Clippy and Dylint passed.

**W5 · Checkpoint presets (Partial).** Linux debug `2730f062e7fe…`.
Five focused tests covered preset overrides, stale history, count changes,
comments and receipts. The retention PTY and signed checkpoint section
of `rust-operator.py` passed with disposable keys. Separate PTYs also
refused edits during signing for both settings. Clippy and Dylint passed.
These checks do not start a provider or wait for a timed save.

**W3 · Lost withdrawal report (Partial).** Linux debug `3f5cba5758e9…`.
With stdout sent to `/dev/full`, two route removals committed, an
unrelated case-sensitive grant remained and replay was refused. The
command exited nonzero with counts and recovery guidance, not route
details. Both route and account tests, Clippy and Dylint passed.
This does not simulate an interruption between policy writes.

**W5 · Input picker (Partial).** Linux debug `ecf6cdab8468…`. With
disposable native age records, an additional capture did not change
selected row identities. Empty, duplicate and invalid choices, Escape
and inventory failure at selection, preview or confirmation made no
save. Three references survived paired capture. No private input path,
slot name, recipient or plaintext appeared. The input, estimate and
mixed History PTYs, sealed inventory and paired CLI tests, Clippy and
Dylint passed. Not proof of separate input backup or decryption.

**W3 · Scoped expiry cleanup (Partial).** Linux debug `53a0313f9405…`.
In two disposable Balanced Bays, six synthetic grants shared one account.
After removing its host binding, route cleanup kept the other expired
route and the active grant in each Bay. A fresh account review removed
only the expired remainder. Broader, stale and malformed approvals
refused; no private values appeared. Focused broker, CLI and adapter
tests, Clippy and Dylint passed. No provider requests.

**W4 · Pinned group selection (Partial).** Linux debug `1f20832771ad…`.
The command copied from the membership pager returned both selected
UUIDs. Plain mode retained independent pins for overlapping groups.
After shrinking the selection, the old revision refused and the new
one omitted the removed member. Four Git/coverage tests, the group
PTY and CLI Clippy and Dylint passed.

**W4 · Group Git review (Partial).** Linux debug `e398063d31a5…`.
Four focused Git and coverage cases plus CLI Clippy and Dylint passed.
A synthetic GitHub checkout moved from untracked upstream to even, then
guest custody, dirty and ahead. An unavailable member stayed flagged;
an unrelated Bay and private ref, URL and filename stayed out. No
catalog created, remote contacted or guest launched.

**X4 · Lost dispatch replies (Partial).** Linux placement lab
`d54a60fd236e…`. A missing reservation reply, heartbeat or grade
each stopped the coordinator at the shared deadline. Only the last
case consumed dispatch. None recorded a result or retried. An already
expired exchange did not start. Fifteen lab tests, Clippy, Dylint and
build passed. Local coordinator checks only, not device qualification.

**R3 · Provider summaries (Partial).** Linux debug `8fad35dfd94e…`.
All 25 source/target policy comparisons distinguished warm reattachment
from cold opens. Plain Plan, interactive Plan and Compare showed the
correct distinction in a synthetic cold guest registry. Named settings
PTY, three unit and seven CLI tests, Clippy and Dylint passed. These are
display checks, not runtime migration results.

**W5 · Automatic save review (Partial).** Linux debug `3b071ecd4f22…`.
Three unit and seven CLI cases passed, including both directions of
the guest reattachment policy change, overrides masking preset changes
and timer removal. Interactive and plain Settings plus profile PTYs
passed, as did CLI Clippy and Dylint. Policy comparisons only; these
checks did not boot a VM.

**W7 · History savings pipe (Partial).** Linux debug `f66fc2c107a3…`.
The typed client rejected stale and inconsistent totals, including
overflow. With a one-byte oversized frame beneath the budget, the older
pipe still reported actual costs while the breakdown refused without
data. After repair the two saves shared 12 bytes. History client tests,
three adapter cases and execution/CLI Clippy and Dylint passed.

**X1 · Peer approval impact (Partial).** Linux debug `394631ee04a0…`.
Both sides saw the same warning with an unreleased note. Rename,
retention and settings previews left the journal byte-identical.
The dashboard PTY cancelled both changes without exposing the exchange
ID or body. Same-name rename reported no impact. Nine targeted CLI
cases, Clippy and Dylint passed. Local synthetic registries only.

**W5 · Retained savings (Partial).** Linux debug `353bdfb878c8…`.
Six history tests, five CLI cases and a storage adapter check passed.
Storage PTYs distinguished 13 repeated bytes across a paired Beginning
and two Draft saves, exercised the compact budget display and checked
mixed history. History and CLI Clippy/Dylint passed. The calculation
uses encoded lengths, not measured filesystem reclamation.

**W5 · Save estimates (Partial).** Linux debug `2a02508e415a…`.
History matched CLI previews for Workspace, Host and Paired in an
80×18 PTY. Two identical changed seven-byte files on opposite sides
showed 14 logical bytes and one new object. Cancellation preserved
Beginning alone. Budget and mixed-history PTYs, both paired capture
tests, CLI Clippy and Dylint passed. Not a disk reservation.

**W5 · Rolling count override (Partial).** Linux debug `c50a2d6fb773…`.
Three TOML/cutover tests and five retention and budget CLI tests passed,
including a lost output receipt and pending defaults. Isolated PTYs
covered Keep newest, Keep all, cancellation, stale approval after a
save, budget changes, missing or wrong signatures, a host edit during
signature review, successful approval and replay refusal. CLI Clippy
and Dylint passed. Synthetic keys and local files; no power-loss drill.

**W4 · Copying panel commands (Partial).** Linux debug `b4949b1a21ef…`.
Six dashboard tests and CLI Clippy/Dylint passed. A 64-character profile
kept its argument boundaries at every supported width through one-line
fit. Isolated Settings, returned guest and History PTYs checked a
70-column preview replay, matching row changes on next/previous,
journal checks, resize and prose markers. No live agent or VM.

**R1/R3 · Sparse staging (Partial).** Two history, five portable,
four encrypted recovery and two microVM staging tests passed. The
portable reader returned at most 1,023 bytes per call; the receiver
preserved the sender’s digest, hard links and sparse allocation.
Encrypted recovery covered a marker spanning a MiB boundary. The
four affected crates passed Clippy and Dylint. Local files only;
no live guest, transport throughput or independent-device claim.

**W5 · Sparse recovery (Partial).** Linux debug `5a5377ae279f…`.
A 4,194,441-byte synthetic file with two short nonzero regions in `/tmp`
used 4,198,400 allocated bytes before capture and 135,168 after extraction
(`st_blocks × 512`); the bytes matched. This is not a typical-space
estimate. File and chunked history tests covered Restore, Undo, hard
links, interior and trailing zeroes, empty files and corrupt input.
Four CLI recovery tests plus history Clippy and Dylint passed.

**W4 · Expected conversation identity (Partial).** Linux debug `75afe3764a96…`.
Six native CLI cases and six dashboard tests passed, plus the isolated
`returned_guest` (plain command replay and 70 columns) and `mixed_history`
PTYs. Verified matching
and changed IDs, cleared selection, incorrect UUID syntax, duplicate
options and disabled capture. Next open keeps the expected-ID check
when the command spans lines. Clippy and Dylint passed. Synthetic OMP/Pi
journals; no agent execution or model request.

**R3 · Group cold directory preflight (Partial).** Linux debug `0df5d666a9c8…`.
A stopped synthetic microVM with a missing or linked saved directory, or
malformed terminal record, reported `cwd_unavailable` without the path.
Changing the entry or restoring the directory reached image verification.
Guest custody took precedence; a missing launch directory did not hide
export status. The guest fixture and seven group checks, Clippy and
Dylint passed. No running guest or cross-host cutover.

**W3 · Scoped deadline inventory (Partial).** Linux debug `9126908d3b14…`.
The same label selected three saved account grants versus one direct
route across two synthetic Bays, including withheld grants after account
removal. Verified the inclusive boundary, malformed or repeated selectors,
literal `--desktop` names and nonzero partial output for a damaged policy
with no known matches. One broker test, two CLI tests, Clippy and Dylint
passed. No live provider or desktop delivery.

**W4 · Selective Settings review (Partial).** Linux debug `da4d4cf54ee7…`.
`rust-palette.py`’s isolated Settings PTYs showed the single-profile
command in plain and full-screen modes, withheld it for fixed or invalid
pins, deferred a profile, then adopted it while stopped. A local edit hid
the selective prompt. Source drift after file preview left the lock and
private bytes unchanged. Fresh approval installed the published file.
Six CLI and eleven configuration tests plus Clippy and Dylint passed.
The PTYs exercised the library, not a live agent.

**W2 · Tracked file followers (Partial).** Linux debug `706148a3889d…`.
Two opted-in stopped Drafts adopted `notes.txt`. Individual, pinned and
diverged recipients stayed unchanged. Source drift, a new transfer hold,
replay and exchanging a profile-group approval for a file-group approval
all failed. A script header on that same mapping required individual
review. Six profile CLI checks, Clippy and Dylint passed. Local registry
only; not a distributed transaction.

**W2 · Tracked file Absorb (Partial).** Linux debug `db8d9aef1c03…`.
A stopped Bay took one published managed file by tracking ID. Changing
the source, removing tracking or rebinding to a different path with
identical bytes invalidated approval. A tree grant and a single-file
grant with another pending mapping both required wider review. The CLI
refused paths and mixed scopes. Clippy and Dylint passed for `bay-cli`
and `bay-profiles`. No desktop notification or agent launch.

**W1/W2 · Single-profile Absorb (Partial).** Linux debug `231505fba003…`.
A stopped two-profile Bay accepted the editor update while style advanced
twice upstream. The next style review adopted its latest version. The CLI
refused a fixed pin, stale head, unrelated local or global edits, missing
ledger and managed files, inherited settings drift in an older lock and
reuse of the profile approval for a full Refresh. Configuration tests,
Clippy and Dylint passed. Local synthetic revisions, not a fleet update.

**W4 · Returned journal inspection (Partial).** Linux debug `46b1e5389c2b…`.
Plain and full-screen PTYs showed the stopped guest selection, not a
resume claim. **p → J** verified a synthetic Pi package. Switching the
returned ID between those keys refused inspection without displaying the
replacement ID or message. The isolated `rust-palette.py` guest case also
passed with a neighboring Bay. Dashboard and CLI checks, Clippy and
Dylint passed. No guest boot or model call.

**R3 · Cold terminal directory (Partial).** Linux debug `c119451c8af0…`.
With a disposable stopped microVM record pointing to a missing directory,
plain Plan and full-screen Next open warned and PTY Open refused without
changing history or taking VM custody. Covered symlink, repair, changed
entry arguments, torn record and pending VM custody. Entry, migration,
dashboard and machine controls passed, including three guest fixtures
under umask `0002`, plus Clippy and Dylint. No guest boot.

**W5 · Inspect a returned conversation (Partial).** Linux debug
`b9bb86f108e2…`. Synthetic guest homes exercised `entry status` with
absent, recorded and unverified Pi selections. `entry verify` rejected
missing history and unresolved custody, matched the external checkpoint
preview for Pi, and verified a returned OMP journal. Host entry controls,
native cold selection, Clippy and Dylint passed. No guest launch.

**W5 · External conversation keys after guest Stop (Partial).** Linux
debug `77bdc076f1ea…`. With synthetic cold homes, the CLI saved and
verified the returned Pi conversation rather than the prior host choice.
Missing, unverified, switched or unresolved guest state refused. Bound
reset refused; a source-free OMP reset rejected a stale selection, then
replaced and verified `origin` with the external key. Native selection,
host-managed session and mixed-context controls, Clippy and Dylint passed.
No live guest or user transcript was used.

**R3 · Guest return reserve (Partial).** Linux debug `ffa5b979bc05…`.
A failed download of an otherwise complete stream left both roots empty;
retry restored both. Checked extraction at the reserve boundary and
permission-aware cleanup with a populated read-only directory and a
symlink to the original. Transport, portable, staging and machine tests,
build, Clippy and Dylint passed. These checks did not fill a disk or
interrupt a live VM.

**R3 · Guest staging reserve (Partial).** Linux debug `fe4e4fb0cc83…`.
The staging writer refused zero headroom and one byte above its remaining
budget, then accepted the exact remaining count. Staging round-trip,
admission, migration, machine and focused Draft checks passed with Clippy
and Dylint. This exercises a synthetic free-space boundary, not a full
disk or concurrent competing mounts. No VM boot.

**R3 · Guest seed size (Partial).** Linux debug `752246ef0cf8…`.
The shared staging path rejected a sparse private cache plus project
exactly filling a 2 GiB guest disk without copying that cache. A smaller
replacement round-tripped. Portable tests covered repeated hard links,
independent copies and growth between link visits. Migration, machine,
admission and focused Draft tests, Clippy and Dylint passed. No VM boot
or filesystem fit guarantee. A separate guest control test for forbidden
commands reported `Broken pipe`; this is not a passing guest qualification.

**D2/D4 · Interrupted entry review (Partial).** Debug `af132f4c2b54…`.
Under an exclusive history lock, Plan withheld command eligibility and
conversation metadata. Next open suppressed the journal action. After
release the original selection was visible. A committed index awaiting
collection stayed untouched and did not authorize a resume prediction.
Dashboard and focused Draft tests, mixed-history and entry PTYs, Clippy
and code-shape checks passed. This checks the index, not object integrity.

**D3/D4 · Optional model access (Partial).** Debug `07648704a183…`.
Plan and Status distinguished no grant, eligible metadata and a withheld
grant after settings adoption. An eligible optional model never satisfied
a missing required name. Six focused Draft tests, requirements adapter,
mixed-history PTY, `scripts/rust-routes.py --bay target/debug/bay --pi
/usr/bin/true`, Clippy and code-shape passed. The staged executable
was for metadata only. No provider request, account or live model.

**D4/BAY-17 · Explicit conversation preview (Partial).** Debug host
`6ac566efd361…`. In a disposable registry, Plan and Status distinguished
the committed Pi selection from a pending switch without changing either
record. Cold launch preparation chose the new journal. Checked missing,
ambiguous, unsupported and unfinished histories, interrupted capture,
new and selected OMP and no message text in results. Six dashboard and
eight focused Draft tests, mixed-history and entry PTYs, Clippy and
code-shape checks passed. Synthetic switches, not a live model run.

**W4 · Cold command eligibility (Partial).** Debug host `bbc496914a96…`.
Checked one-shot success, nonzero exit, lost exit and missing executable;
none permitted a repeat. A recurring command allowed its first launch
and a later run after recorded success. A broken receipt blocked that
repeat without modifying the receipt. Warm and interrupted readings
omitted cold eligibility. Dashboard, focused Draft, Process and Container
entry PTYs, Clippy and code-shape checks passed.

**W4 · Cold entry previews (Partial).** Debug host `61667f66f712…`.
Process Draft and Live: Plan, Status and the plain console identified
missing and linked directories. An interrupted capture left the marker
intact and readiness unknown. Repair restored readiness. A detached
command could move its own directory and rejoin without a cold check.
Six dashboard and five focused Draft tests, entry PTYs, Clippy and
code-shape checks passed. No guest filesystem inspection.

**W5/W7 · Stopped history storage observer (Partial).** Debug host
`22cfe91e9784…`. A separate host pipe reported protected and rolling
charges and measured allocation without labels, selectors or host free
space. Damaged object sizes above the saved budget returned no sample
instead of projecting eviction. Covered lock contention, interrupted
capture, rename, unrelated capabilities, missing vs null budget and
expired readings. Focused lifecycle, Draft, encrypted turn reuse, typed
history, adapter, Clippy and code-shape checks passed. Not a content
verification or a scan-latency bound.

**W4/W5 · Unrecorded exits (Partial).** Debug host `4cb15e9c918c…`.
With Stop-on-empty enabled, a missing claim prevented recording a real
command exit. A subsequent successful manual save kept the warning and
left shutdown suspended. Explicit Stop preserved the unresolved claim.
The control decoder accepted a combined warning with an oversized
storage detail. Runtime tests, entry PTYs, Clippy and code-shape checks
passed. No wall-clock timer soak in this check.

**W4 · Lost working directory (Partial).** Debug host `8d1c968824b7…`.
Process Draft and Live PTYs rejected missing and symlinked directories
with unchanged history and an unclaimed command. After repair the command
ran once, moved its own directory, detached and rejoined the running
process. Confinement, group, migration, entry, Clippy and code-shape checks
passed. This is a precheck, not a reservation against concurrent edits.

**W4/R1 · Image shell availability (Partial).** Linux debug `658036fcd860…`.
The entry PTY drill refused a Bash-only OCI target for `host_shell="sh"`
during enrollment, refresh and migration preview. No migration archive
or settings change resulted. Missing custom commands still fail inside
the barrier. Image, configuration, migration and recovery tests, Clippy
and code-shape checks passed, including legacy non-executable inventories:
settings can settle against unchanged pins but cannot authorize launch.
Executable mode is not evidence of working runtime libraries.

**W5 · Count reduction estimate (Partial).** Debug host `ca24cc556587…`.
14 history, 11 configuration and nine Draft cases passed, including a
committed exact-fit byte budget, shared ciphertext, pins, repeated Undo
dependencies, stale approval and compatibility with compact recovery
records. Clippy and code-shape checks passed. Estimates precede new
data; they are not filesystem release measurements.

**W4 · Approved interactive shell (Partial).** Linux debug host
`08a2e3bafd47b0bb6fccbee6de26445812756a305d752a37cc04941094874e02`.
`scripts/rust-entry-exit.py` verified `/bin/sh` inside a Process Draft
for the primary, separate prompt, warm rejoin after defaults changed,
successful preset successor and manual shell. The command ran once.
A Bash-only OCI image refused sh and reported stopped immediately,
with the socket and scope retired before returning the launch error.
Configuration, profile, Draft recovery and recipe cases, enrollment,
routes, Settings, Clippy and code-shape checks passed. No gVisor run,
guest shell change or automatic image shell discovery in this check.

**W1 · Effective source parity (Partial).** Debug host
`d9664185959452de83b67c00707b08abeadaf88939aea85591280930a8fff654`:
10 configuration and 12 Draft cases, routes and Settings PTYs, enrollment
picker, Clippy and code-shape checks passed. Enrollment and `--sources`
identify the default route requirement, individual approval and derived
shutdown delay without changing existing locks. No provenance is inferred
for locks missing the source record.

**W4/W6 · Private WIP deadline display (Partial).** Linux debug
`605900b61453…`. A 100×20 PTY showed the original expiry in UTC on
**W** and after a pause in plain `wip`. Without a recorded deadline
the view said so. The private server saw no inspection request, and
the scoped Git shelf pipe still omitted the deadline.

**W3/W6 · Scheduled Git account deadlines (Partial).** Linux debug
`0ad8bb1ced08…`. `rust-wip-publish.py` checked the original deadline
after removing the private binding and replacing it with an expired one.
The next changed-tree tick paused without contacting the server. A
schedule without expiry reported null; damaged expiry metadata made the
shelf unavailable. SHA-1 and SHA-256 local HTTP publication and
`rust-wip.py --cuts` recovery passed. No hosted account or renewal.

**W4 · Occupied import comparison (Partial).** Linux debug `eefe4df06adf…`.
The 60×12 mixed History PTY opened **J** then **M** on a refused repeat
import. The comparison matched before edits, withheld a match after an
equal-length journal edit or writer contention, and displayed both IDs
without message text. Selection and the refusal remained unchanged.

**D2/W5 · Reconcile a conversation import (Partial).** Linux debug
`00fd449eab50…`. Snapshot tests covered duplicate UUID text outside the
header, a changed OMP blob, missing change history and a changed or
missing recovered Pi note. The mixed History PTY compared the exact
import, refused an equal-length edit and the original UUID, and preserved
selection. Disabling session, attachment or required note access refused
comparison; a note-free save still matched with notes disabled. In
`rust-cold-handoff.py receive --compare-import`, the inherited conversation
matched after an offline fork, with a separate journal and note inventory
and wrong-key refusal. Separate disposable registries on one Linux machine.

**D4 · Selected OMP continuity (Partial).** `rust-herdr.py --omp PATH
--omp-resume` uses a private Herdr server and network-off Draft. The native
OMP view displayed the selected older message, not the newer sibling,
before and after forced tab loss and on cold reopen. Pending input remained
editable only on warm rejoin. Both encrypted Stop captures verified and
each session-only Restore preview identified the selected UUID. The sibling
was byte-identical; neither unsent marker appeared in the journals. Also
exercised with `--pi PATH --pi-first-use`. Synthetic journals, no inference.

**D4 · First key after attach (Partial).** `rust-entry-exit.py` checked
raw input at the writer and Watch banners and exact terminal restoration
after immediate Watch detach. On a separate private PTY, sending Escape
at the Watch banner, waiting 20 ms before the next key and splitting
that key across another 15 ms detached for all three extended Ctrl-]
encodings. No scheduling guarantee under host pressure.

**D4 · Warm terminal input modes (Partial).** Linux debug `04f9fcdbbba9…`.
`rust-entry-exit.py` observed focus reporting and xterm modified keys
level 2 on reattachment after extended detach. Terminal tests covered
fragmentation, resets, query omission and invalidating level 2 on an
unsupported level 3 update. `rust-console.py --stop-review`, private
Herdr shell, offline OMP, Pi first and returning views, `rust-tmux.py
--strip`, Clippy and Dylint passed. Not full keyboard protocol emulation.

**D4 · Extended detach approval boundary (Partial).** Linux debug
`03a4d012529f…`: `scripts/rust-console.py --bay target/debug/bay --stop-review`
passed on private Process PTYs. Queuing `y` and Return with each of three
extended Ctrl-] encodings did not approve Stop, with or without a save.
Escape retained control. Pending handoffs refused after paste or focus
loss without running the queued `y` shell function. A fresh approval
issued another writer lease. This tests input already queued at review,
not arbitrary terminal remapping.

**D4/W4 · Extended detach and Pi first welcome (Partial).** Linux debug
`03a4d012529f…`. The private Herdr 0.9.5 cold Pi view initially remained
attached on Ctrl-]. An isolated keyboard probe observed `ESC [ 27;5;93~`
instead of byte `0x1d` after enabling `modifyOtherKeys`. With the new
decoder, `scripts/rust-herdr.py --bay target/debug/bay --herdr "$HERDR"
--pi "$PI" --pi-first-use` dismissed the real Radius offer with Escape,
waited for a settled editor, continued unsent input across abrupt tab loss
and detached after cold reopening. Both authenticated Stop points named
the selected Pi journal, not its sibling. Tested with synthetic existing
journals and offline Pi `f399e8d4ac4c…`, not account setup or inference.
Missing `--pi` refused. Returning Pi, OMP and shell controls passed.

`bay-cli` terminal tests, `rust-entry-exit.py`, `rust-tmux.py --strip`,
Clippy and Dylint passed. Watch ignored bracketed paste and detached on
extended presses. In three disposable Watch PTYs, send Escape after the
title, then 20 ms later send the first three bytes of `ESC [ 27;5;93~`,
`ESC [ 93;5u` or `ESC [ 93;5:1u`, then the rest after 15 ms. All three
exited successfully. No guarantee for arbitrary key encodings or slower
fragmentation.

**W4 · Returning Pi composer in Herdr (Partial).** Linux debug
`77c2bb4e0a3d…`, Pi `f399e8d4ac4c…`, private 160×42 Herdr 0.9.5.
`scripts/rust-herdr.py --bay target/debug/bay --herdr "$HERDR" --pi "$PI"`
passed alone and with `--omp "$OMP"`; the shell-only control also passed.
First use showed the model name **before** the Radius overlay and did not
accept the test text. The returning-user fixture sets Pi's
[`radiusIntroShown`](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/src/core/settings-manager.ts)
in a disposable home. After abrupt tab loss the operator could append to
the unsent line. The selected Pi ID survived both views and Stop; the
competing journal was byte-identical. Encrypted verification passed and
a session-only Restore preview identified the exact selected source.
No inference, first-use onboarding or unsent-text recovery after Stop.

**D4 · BAY-11/21 · Native OMP draft text in Herdr (Partial).**
Linux debug `77c2bb4e0a3d…`, OMP `91383cac9bee…`, Herdr 0.9.5,
160×42. Repeat the private Herdr drill below with `--omp /absolute/path/to/omp`.
The initial eight-second enrollment deadline expired copying and checking
the large executable; only the tool enrollment allowance changed to 90 s.
Both optional and shell-only runs passed. With networking off and a
synthetic model configuration, closing the tab left OMP detached. A
fresh approved pane showed the Draft label and a single editable line
combining the original unsent text with the newly typed suffix. After
detach and Stop, no discovered session JSONL contained the marker (an
unused composer need not create a journal). No inference, streaming
reply, cold composer recovery or multi-agent capacity claim.

**D4 · BAY-11/21 · Herdr tab loss (Partial).** Linux debug `77c2bb4e0a3d…`,
`python3 -IB scripts/rust-herdr.py --bay target/debug/bay --herdr /absolute/path/to/herdr`
with pyte and a private Herdr 0.9.5 server. Closing the registered Draft
tab mid-line at 160×42 left the shell detached. Inspect and Focus failed;
the neighboring host pane retained its terminal ID and focus. A new pane
required approval, displayed the pending text and produced two distinct
expected replies with the old shell variable. Explicit detach, Stop,
stale-view controls and private server cleanup passed. Not a model turn
or a cold recovery test.

**D4 · BAY-11/21 · Lost tmux window during input (Partial).** Linux
debug `77c2bb4e0a3d…`, tmux 3.8. `scripts/rust-tmux.py` passed with
and without `--strip` on disposable sockets. At 122×32 Draft and
72×32 LIVE, killing the active window halfway through shell input
left the Bay detached. Stale focus refused. A new approved view showed
the unfinished line, retained the shell variable, completed the exact
line and accepted a distinct second input. All 26 sampled status rows
showed the expected mode and label. Cleanup reported inactive. Not a
test of OMP composer state, machine failure or a custom tmux layout.

**R1 · Stable verification inputs (Partial).** Linux debug `77c2bb4e0a3d…`:
`verified_receipt` refused replaced and missing key material. All four
`scripts/rust-cold-git.py` paths passed; extra links refused before a
Verify pin match or receipt, and on the reconstructed full archive in
Combine comparison. Removing the temporary alias allowed verification.
Focused transfer, group and Draft tests, Clippy and Dylint passed.
This recheck does not prevent changes after the report.

**R1 · Match a rotated backup after receipt loss (Partial).** Linux
debug `e11cd4c481b5…`: `scripts/rust-cold-git.py` passed all four
source-free full/incremental Draft and Live cases. After `/dev/full`
lost the receipt, `verify --rekeyed-from` matched independent readback.
An older rotation, incorrect source or destination pin, reused key,
missing source options and extra hard links to either archive refused.
`group_rekey` rejected changed private home bytes despite matching
inventory. Focused transfer tests, Clippy and Dylint passed. Local
files only; not an independent-media recovery or key retirement test.

**X2 · Historical checkpoint verification (Partial).** Linux debug
`e2709b1876bc…`: focused catalog and Draft tests, Clippy, Dylint and
the opt-in `private_defra_scoped_projection` passed. `catalog checkpoint
--at` returned the earlier pin and protection state, distinguished
Beginnings by history and refused contradictions after the cutoff.
A missing later document blocked the historical private query; replay
restored local/native parity. No cross-device replication claim.

**R1 · Recover a lost Combine receipt (Partial).** Linux debug
`2b6ff7741b2c…`: `scripts/rust-cold-git.py` passed Draft and Live,
full and incremental, after synthetic source removal. A reconstructed
archive remained identifiable after `/dev/full` dropped the receipt;
`combine --compare` returned the same pin as independent Verify. An
older valid full backup of the same Bay failed. Focused incremental,
recovery and Draft tests covered changed blocks, hard links, deleted
files, missing home, unavailable vault, wrong pins, wrong key or base,
torn and trailing bytes, and conflicting output options. Clippy and
Dylint passed. Demonstrates matching contents, not freshness or proof
that either input copy is independently stored.

**W4 · Read-only preset inventory (Partial).** Linux debug
`a59463d78adb…`: six focused tests and `rust-entry-exit.py`'s
`preset_picker` passed with `entry list --receipts`, Next open and
plain `plan`. Identical commands with different schedules had the same
outcome and opposite replay eligibility. Damage returned an incomplete
report, not an unclaimed command. Separate checks covered no presets,
a dotted name, hidden arguments, writer contention, pending transfer,
active Process and synthetic VM configurations. No proof of task effects.

**W4 · Named command receipts (Partial).** Linux Process debug
`8b8a2f51d671…`: six focused Rust tests, Clippy, Dylint and the
`preset_picker` PTY in `scripts/rust-entry-exit.py` passed. A consumed
one-shot and a damaged, incomplete, nonzero or signaled command did not
reach confirmation. A cold-open alias disclosed exit 0 at 60×12, ran
once after approval and refused a later reset during confirmation.
Confirmed the log contained exactly two entries including the original
run. No claim about effects of commands that exit successfully.

**R1 · Cold handoff with a tool bundle (Partial).** Linux debug
`e0260c2db6dc…`: ran [Prepare and Receive](reference/rust.md#rehearse-a-handoff-to-a-second-operator)
with and without `--with-tools`. Copied the archive, inventory, toolkit
and separate keys into new private directories; removed the temporary
source copies. Wrong mode, linked toolkit, extra files, missing and
changed manifest or executable failed. Restoring the original copies
passed the installation hash, Git, home, history, grant isolation and
fresh Pi conversation checks. Disposable registries removed. Single host
only; repeat with independent operators and storage before qualification.

**W3 · Saved route preflight (Partial).** Linux debug `e0260c2db6dc…`:
five focused tests, Clippy and Dylint passed. `policy required --check`
was silent on success; an eligible first operation could not mask a
missing or mismatched second one. Withheld, busy, pending transfer,
active Process and synthetic guest cases refused. A two-second local
grant passed before expiry, then failed without naming the route. No
provider or credentials used; not an online service check.

**X4 · One dispatch per epoch (Partial).** Linux placement lab
`0cea61a4fb88…`: 14 tests, Clippy, Dylint and build passed. The
coordinator fenced unsolicited grades before and after retirement,
refused duplicate dispatch and recognized an exact replay after expiry.
The replacement reader rejected short, wrong or extra input; a helper
returning an extra reply byte failed even with a successful exit.
Local tests only; no new two-kernel or physical-device qualification.

**W2 · Scoped executable check (Partial).** Linux debug `98fa0de758dc…`:
six focused Rust tests and both `tool_review` consoles passed. A stopped
Bay with two tool names sharing one digest verified by name and UUID
while an unrelated Process was running. The active target and global
verification refused. A damaged sibling did not block UUID selection.
Synthetic microVM and Full VM settings refused image inspection. No
publisher authenticity or runtime compatibility claim.

**W4/W5 · Fleet retention alerts (Partial).** Linux debug `f8bb942ec14f…`:
eight focused checks passed. On an isolated D-Bus, two disposable Bays
with a files-only point and a synthetic encrypted Pi save produced no
default alert. `--retention --notify` delivered one fixed reminder.
A busy second history took priority without hiding the known count.
Pinning the session left the files-only expiry silent. No real desktop
session, account, scheduled notification or unattended save was used.

**W5/W7 · Redacted retention observer (Partial).** Linux debug
`684a020c9e7f…`: two protocol and four adapter tests passed, including
pinning, a byte ceiling, busy and interrupted history and separate
event/retention permissions. An independent Python frame client matched
the host preview for a verified, encrypted synthetic Pi checkpoint:
one session at risk with `retain = 1`, none with `retain = "all"`.
Wrong owner, workspace or generation returned `stale` without output.
No third-party display or storage availability claim.

**R3/W4 · Reviewed guest capture retry (Partial).** Linux debug
`0f339e99fb10…`: ten focused Rust checks and `rust-console.py --stop-review`
passed. Synthetic microVM and Full VM custody records under Manual:
CLI and 110×30 terminal reviews distinguished plain retry from a retained
explicit save; setup, installation and cleanup refused both new reviews.
A missing Full VM exercised stale refusal after emergency shutdown and
repeated capture failure, without changing history. Real guest operations
and the separate quiet-host same-disk control remain unqualified.

**R3/W5 · Interrupted guest installation (Partial).** Linux debug
`155eecb42330…`: nine focused cases passed. A validated offline Pi
microVM configuration resumed after the project directory swap, retained
the new files and torn terminal record, verified Beginning and a single
explicit Stop point with the conversation omission, then replayed the
committed phase without a second save. A synthetic missing Full VM
tested regular and explicit capture failure: Next open was readable
while stderr stalled and retry with `/dev/full` preserved the error.
No live boot, attach or provider cleanup claim.

**R3 · Backup report delivery (Partial).** Linux debug `9d2691703b08…`:
15 focused checks passed. With stdout full, nonblocking exclusive locks
succeeded on the registry, workspace, original, encryption key and
signing key during settings kit preview and publication, Live and Draft
verified export, comparison and delta replies, and fork ancestry list,
verification, receipts and comparison. The drained JSON matched the
selected operations. Synthetic local paths; no independent device claim.

**Peer acceptance · Diagnostic backpressure (Partial).** Linux debug
`59ada21e5049…`: 24 peer and two CLI tests passed. The `blocked-warning`
and `lost-output` cases in `scripts/rust-peer-crash.py` passed for files,
creates, replacements and deletions in Live and Draft. With stderr full
after a torn synthetic Pi journal, the sender still observed `staged`,
the receiver observed `received` and an incomplete save, and Undo
restored the previous contents. These are local, one-way channels, not
a remote transport test.

**R3/W1 · Stalled transition replies (Partial).** Linux debug
`4beb5d715591…`: with a full output pipe, another reader could acquire
the registry, workspace and original during Rename preview, Remap,
exchange toggles, Live/Draft conversion, Process → Container, receipt
lookup and rollback checks. A separate full diagnostic pipe with a torn
synthetic Pi journal left the Mode and Migrate receipts readable before
the omission warning drained. Seventeen focused Rust checks, operator
and Restricted rehearsals and stale remap PTY passed. This tests report
delivery, not holding a signer prompt open or migrating a running VM.

**W3/W4 · Grant continuity at adoption (Partial).** Linux debug
`bb53a46c564e…`: six focused Rust cases, named Settings in both consoles
and mixed-journal History passed. A retention-only preview left a required
route eligible; confirming the edit withheld the old grant and blocked
the dependency check. Two eligible profile followers received warnings.
No provider request or automatic reapproval was made.

**W1/W3 · Network override effects (Partial).** Linux debug
`2ac705cac96a…`: eight focused configuration and mode tests passed.
A cleared inherited list, changed operation on the same name, duplicate
names, Restricted push and Off with dependencies were distinguished
without changing the lock. These are configuration checks, not tests
of broker eligibility or provider access.

**W1 · Preset inheritance (Partial).** Linux debug `0d2eeec8f885…`:
six focused configuration tests passed. Removing just the local frequency
or empty preset preserved explicit false, empty write lists, the timer,
zero grace and Keep. Invalid or missing inheritance was distinguished
from no override. Offline microVM and Full VM proposals reported
guest-managed shutdown; no image or guest execution was involved.

**W4 · Read-only receipt views (Partial).** Linux debug `f1100e2c8515…`:
`rust-grace.py` checked **U** across a 90×13 scrolling terminal and
`history receipts` with `TERM=dumb`. Both identified the active Draft,
receipt and after-Stop preview without Undo or private file contents.
The narrow Live/Draft recovery and mixed-journal console cases passed.

**W5 · Undo receipts during host work (Partial).** Linux debug
`ef0342f7c171…`: `rust-grace.py` withheld an object referenced only by
Undo. Receipt listing and `origin` verification succeeded, while `--all`
refused. Restoring the object, stopping and confirming Undo recovered the
exact file. Missing exchange and malformed filters, restore staging,
pending cleanup and writer contention were checked. Four focused Rust
cases covered Live and Draft peer acceptance and Restore recovery.

**W5 · Verify during a host run (Partial).** Linux debug `6c9ea5f1f306…`:
`rust-grace.py` replaced a stored object with a same-size, same-mode
copy differing by one bit. The affected point and `--all` failed;
`origin` still verified and the index stayed unchanged. Reinstating the
original object restored verification. Writer contention, pending cleanup,
restore stages and expired points refused. The five parallel-reader tests
and three stopped conversation verification cases passed. No active
conversation decryption or live guest disk reads.

**W5 · Active history inspection (Partial).** Linux debug `162f8ed9c00c…`:
`rust-grace.py` checked retained, pinned and expired lookups, usage,
writer contention and restore stages. After a refused Stop, usage reported
pending cleanup; lookup and History **v** refused without changing the
capture marker or index. The active terminal hid the registry path when
approved settings became unsafe. Stopped mixed-journal and 60-column
budget panels passed. This covers host terminals, not running VM disks.

**W5 · Reviewed manual saves (Partial).** Linux debug `7770f8a0e4fb…`:
focused Draft and reader tests, `rust-grace.py` and
`rust-console.py --stop-review` passed. A restarted supervisor rejected
the old confirmation even when delivered directly with unchanged history.
On a private 258 MiB tmpfs, a 3 MiB allocation crossed the warning
threshold; the earlier approval failed, and a fresh approval saved once.
The 60×12 encrypted Pi expiry review still paged and cancelled. This
approves the save policy, not the exact bytes of actively edited files.

**W5 · Stop and Save loss details (Partial).** Linux debug `e5294931da8d…`:
`rust-grace.py` checked three rolling losses in CLI JSON and both
60-column terminal reviews, including a UUID inside a label. A separate
60×12 PTY test paged through a synthetic encrypted Pi loss, kept the
native session UUID out of the review and cancelled. The 60-column
History budget drill, `rust-console.py --stop-review`, focused retention
tests, Clippy and Dylint passed. Detail expansion refused a changed
pin set and left a capture marker untouched. Additional expiry under a
byte limit still depends on the data actually captured.

**R3 · Same-disk Stop expiry (Partial).** Linux debug `ef8865a15bec…`:
the offline machine test read legacy microVM and Full VM records, rotated
admission twice and rejected reuse of both review IDs without changing
disk ID or verified history. Cold install and two Draft regressions passed.
The new `scripts/rust-vm.py` same-disk assertions for emergency shutdown,
warm execution and repair **still need live qualification**: the host
guard refused admission before any new guest at 5.62% full-memory PSI
avg10 (required below 1%). The preceding disk-only run is not evidence
for this change.

**D2/W5 · Reviewed CLI Stop (Partial).** Linux debug `854e01b35b0a…`.
`scripts/rust-grace.py`, `scripts/rust-console.py --stop-review` and
a separate bound-folder test covered changed expiry after Pin, Manual
versus explicit save, a new run with unchanged history, new and replaced
clients, pending handoff, invalid options and successful confirmation.
Four Draft regressions passed. `scripts/rust-vm.py` cases `cuts-microvm`
and `cuts-fullvm` rejected substituted disk IDs, treated outstanding
scope without a disk as uncertain, and took a single explicit checkpoint
after reopening to repair an unsupported file. Guest review identified
a disk, not individual boots on it. No independent host qualification.

**W5 · Active History listing (Partial).** Linux debug `debaa0f1ad25…`:
11 Draft and parallel-reader regressions, three restore tests, two inspector
model tests and `scripts/rust-grace.py`. Detached History matched the CLI
after pinning. An old sparse cursor, pending transfer, active writer and
restore stage refused reads. A budget refusal left the last committed
list readable without cleaning the failed capture. A separate six-pin
listing blocked on a 4 KiB output pipe across Stop and restart, then
returned the original snapshot exactly. In isolated Xvfb, Ctrl+K →
`history retained` showed the active/stopped distinction in Iced and
WebKit. Not guest or cross-host evidence.

**W5 · Pin before Stop (Partial).** Linux debug `39744743cdce9124baf715204e0508360d8e677668784aae95caf6f0f152f775`,
`scripts/rust-grace.py` in a disposable delegated scope: a detached shell
kept its run epoch and both older points despite a reduced rolling count.
After a later save and Stop, the selected manual point remained pinned
and all retained contents verified. With manual frequency and identical
index bytes across restart, the old approval failed. History matched the
CLI plan, cancelled uppercase Y, accepted lowercase y, and refused active
Unpin. Tested history contention, disabled pins and lost/uncertain replies
(the latter by unit test). Not guest-runtime or power-loss evidence.

**X3 · Inspect a prepared poll (Partial).** Linux debug `a470e7e5b946…`:
21 peer device tests and two private registries. With local PINC and
Vera helper pins, `peer requests --direct` returned no rows before
preparation and after cancellation. `/dev/full` on preparation reported
the pending UUID. Repeating preparation preserved its deadline. Manual
resume of that UUID and inspection with either helper absent failed.
Manual request and receipt replay controls passed. In a private
loopback-only namespace, real PINC/Vera polls returned matching normal
and lost-output receipts. The pending list was empty before preparation
and after acceptance. UDP send counters stayed unchanged across
inspection and refused manual recovery. `tests/pair/status.sh` was
syntax-checked; this was not a two-guest or independent-host run.

**D2/D6 · Source-free receiver rehearsal (Partial).** Linux x86-64,
extracted `2673bf59` and development `b044066ff589`, each tested
separately. Run [Prepare and Receive](reference/rust.md#rehearse-a-handoff-to-a-second-operator)
in separate processes. Copy both directories, remove the temporary
source copies, then receive from the copies alone. The independent
inventory matched after inert import and offline fork. Beginning,
pin-only marker and unsaved work were distinct. An altered point ID
(`origin`, recomputed inventory pin) failed the pinned-tree check.
Wrong inventory pin, truncated archive, unexpected file, nonempty
preparation directory and swapped key use failed. The encrypted
Pi-format message and earlier note recovered without replacing the
newer note. Temporary roots were removed. Same login and host: no
independent operator, trusted distribution, native agent or D6 pass.
The separate runner is not part of the frozen six-control set.

**W2 · Tool replies under backpressure (Partial).** Linux debug
`b044066ff589…`: eleven tool lifecycle tests. A full pipe stalled
inventory and both phases of add, bundle, remove and store installation.
Another inventory completed in each case. A confined batch ran before
the add receipt drained. `/dev/full` failed without an inventory panic.
No concurrent mutation was requested.

**R3 · Named entries across barriers (Partial).** Linux debug
`2510004ee58b…`: ten focused Rust tests, including settings comparisons
for all provider pairs. `rust-restricted.py` preserved one approved
preset through a Process → Container move. `bay -i` showed how many
entries would become inactive, not their names or arguments. No guest
launch or validation of preset dependencies on a different image.

**W3 · Sealed reply backpressure (Partial).** Linux debug `5afe69c4510c…`:
12 native lifecycle tests and eight unit tests passed. A synthetic
`age` fixture blocked stdout after the first JSON line on five previews
and four receipts (capture, verify, export, withdraw). Exclusive locks
on registry, workspace, history, input directory and files were available
before draining each pipe. Validation returned true separately; its
one-line result wasn't stalled. All five approved actions were audited.

**W2 · Registry-local tool reuse (Partial).** Linux debug
`32f68cdf60fa…`: Draft and group tool tests plus `rust-operator.py`.
Added, replaced and installed a complete recipe from existing shared
objects. Withdrawing an object during signed approval left the slot
empty. Missing, changed and mixed-source inputs failed. A new signed
operation succeeded after restoration. No VM image changes, automatic
application data rollback or online acquisition.

**R3 · Migration entry directory (Partial).** Linux debug
`1d4664bd3cb4…`: ten Rust tests and `rust-restricted.py`. Process →
Container started an attached shell at the reviewed subdirectory and
a manual batch in a path containing spaces. Changed destination, stale
startup approval, missing path, symlink, traversal and absolute path
were refused before backup. Restored backup kept the prior executable.
Nested microVM and root-only Full VM settings were checked without
launching guests.

**X1/X2 · Scoped recovery and profile flags (Partial).** Linux debug
`1eb5424d1ed9…`: 16 focused Rust cases plus private DefraDB replay
with stale and rebuilt projections. Two disposable Drafts and the
channel PTY demonstrated separate approvals. A verified full export
cleared the recovery flag; another checkpoint and a changed profile
set both flags. Pausing the receiver prevented both pending releases.
No network replication, independent machines or automatic acceptance.

**W3/W4 · Active sealed inventory (Partial).** Linux debug
`d4d52549173d…`: 12 sealed tests with native age enabled and five access
tests. In a running Process Bay, two synthetic interrupted export records
appeared as two unknown outcomes in the console without slot names,
revision IDs or contents. With stdout blocked on each of List, point
Status and four Audit views, a second process acquired registry,
workspace and history writer locks. No release or retry was attempted.

**W7 · Batch history contention (Partial).** Linux debug `daea49c07b36…`:
23 Rust cases, PTY retries and disposable CLI batches. Held readers
and writers refused cold launches. When contention began during Exec,
the host reported the actual exit (0 or 7) and an unconfirmed save.
The adapter retained a terminal `lost` receipt, not permission to rerun.
GDB observed `fsync` on both an edited Draft file and its directory after
a refused save. An unreadable file produced both diagnostics. This is
syscall evidence, not a physical power-loss test.

**D2/W5/W7 · Paused workload custody (Partial).** Linux debug
`6018d155f7b5…`: 30 focused Rust tests, including all seven interactive
trigger variants and the adapter's failed-operation replay. A live PTY
wrote six lines after six refused saves (manual, normal Stop, explicit
Stop, each under shared and exclusive history locks). No new manifests
until release; one explicit Stop then verified. Private-bus and
`rust-stop-race.py` checks passed. Timer admission was tested directly,
not by waiting for a wall-clock deadline. This supersedes the timer
lock limitation below; it does not bound filesystem latency.

**D2/W5 · Manual Save contention (Partial).** Linux debug
`b693ab2489a7…`: 21 focused tests plus a private-bus Process run.
Exclusive and shared locks on running history returned review notices,
left the manifest set unchanged and allowed status while held. Save and
Stop succeeded after release. This resolves the blocked manual admission
below, not a concurrent automatic timer already waiting on a lock.

**W4/W5 · Completion notifications (Partial).** Linux debug
`3ea769e121ef…`: nine Rust cases and a disposable Process workspace
with a private notification bus. Stopped and active Save, workspace
contention, committed Save with `/dev/full` output, explicit Stop and
already-stopped retry each sent one fixed message. The failed receipt
created exactly one point and asked for review. No change to command
results without a bus. A separate held-history test blocked in the save
path; workspace contention is not evidence about a busy history.

**W4/W5 · Host recovery alerts (Partial).** Linux debug `8995642b9bab…`:
seven Rust cases, including missing history during guest setup, both guest
journal types, busy locks and a torn conversation. An 8 MiB disposable
tmpfs reported low space. A private D-Bus service received no clear-scan
notification and exactly one fixed message for busy history. A Process
handoff remained pending after observation. A damaged custody record
counted as both attention and unavailable without repair. The guest
checks used custody records, not running VMs.

**W6/W7 · Git shelf observer (Partial).** Linux debug `f9086072e450…`:
typed validation covered freshness, acknowledgement consistency and
0/512 MiB/limit+1 sizes. Three adapter tests covered scope, busy and
damaged shelves, identity and replacement. Local SHA-1 and SHA-256
smart HTTP drills checked confirmed, unconfirmed/paused and unavailable
publication with no observer network requests or private fields.
`rust-wip.py --cuts` passed. No remote freshness or timer-readiness claim.

**D0 · Guided enrollment choices (Partial).** Linux debug `c53e9e40ebb3…`:
seven Rust cases, `rust-workspaces.py --enrollment` and the palette
`guided_options` rehearsal passed. Checked Process overrides, unmodified
inheritance, stopped OCI creation, gVisor selection and cancellation,
stale image and defaults refusal, inherited OCI with incompatible network
and explicit Off clearing required routes, and plain Live overriding OCI.
At 42×11, cancelling Entry left the registry unchanged. These are setup
checks, not evidence of gVisor startup or an independent-machine pilot.

**W6 · Git shelf receipts (Partial).** Linux debug `62e74fde9e93…`:
while each of Status, Save, unchanged Save, List, Compare, Inspect and
Unschedule was blocked on a full pipe, another process could exclusively
lock the registry, workspace and shelf. `/dev/full` after local Save
reported a committed save; Status verified sequence 1. Local smart HTTP
covered lost single and account cancellation replies with SHA-1 and
SHA-256 repositories. Both formats passed `rust-wip.py --cuts`, including
offline recovery of an older bundle. No live remote or external scheduler.

**D0/W5 · First-use retention review (Partial).** Linux debug
`3f6608c62e97…`: 11 focused Rust cases and `rust-workspaces.py --enrollment`
passed. Both Settings consoles showed one at-risk point without its ID
and warned that new pins were disabled even when the proposed policy
enabled them. Enrollment covered unlimited count, Frequent and explicit
Open override. These checks do not replace the frozen first-use pilot.

**W5 · Purge identity (Partial).** Linux debug `7823f2603a7c…`: 18 Rust
cases, including an inconsistent birth time with matching device and
inode, legacy recovery records and current creation-time coverage. At
`discard_at` a replay still held the exact retired directory open. Repeated
the final-unlink, parent and receipt sync, inventory and owner-read drills
below. Older decisions retain their weaker device/inode check.

**W5 · Interrupted Purge (Partial).** Linux debug `a9b8897a283d…`:
17 focused Rust cases. Killed before cleanup and again in a separate
run after last unlink, before the completion record. Both CLI listings
exposed the retry confirmation; plain and full-screen PTYs hid it.
Separate replay cuts forced `EIO` on each rename parent, inventory and
owner read; all preserved the retired tree. Failed completion directory
sync and failed resync both identified the committed purge. Retrying
preserved the final receipt inode and timestamp. These were process cuts
and synthetic I/O errors, not physical power failures.

**W5 · Quarantine reply recovery (Partial).** Linux debug `68ecbb3c7ce7…`:
16 Draft/group cases, trash PTYs and both local Git upload fixtures.
Forced `EIO` on each directory sync after Put and Restore: the move was
visible and Bay reported uncertain durability, not failed output. Full
pipes during List, Put, Restore, Recover, Revoke, Purge and replay left
registry and relevant workspace locks available. Lost confirmations on
`/dev/full` identified the committed UUID. Interrupted cleanup preserved
the review and both redacted console views. No power-loss claim.

**W5 · Quarantine loss review (Partial).** Linux debug `2e57b3e4b471…`:
Draft, group, history and narrow/plain trash tests passed. A sparse
1 GiB file, symlink and internal and external hard links matched both
`du -B1` and `du -B1 --count-links`. Retired Undo data remained counted
after Reset. A fork with no local conversation reported its inherited
encrypted checkpoint and receipts separately. Interrupted capture,
missing fork receipt and missing ancestry each blocked Purge without
blocking Restore. Verified the repaired ancestry. No claim about actual
filesystem reclamation or independent backup availability.

**W5 · Expired checkpoint identity (Partial).** Linux debug `702a33a70846…`:
11 CLI and 15 history store/publication cases. `checkpoint lookup`
distinguished released Beginning, pinned, protected, unknown, expired and
wrong-history IDs. A collected Pi save retained its sequence and digest
without revealing the label or conversation. A missing manifest did not
become an expiry. Held workspace/history writers and interrupted capture
blocked inspection without cleanup. No audit continuity across Reset:
the new history rejects the old UUID.

**W4b/BAY-08 · Console receipt identity (Partial).** Linux debug
`f12c5881c8ba…`: `scripts/rust-palette.py` narrow recovery and mixed
history PTYs checked whole project, path and Undo IDs against persisted
receipts, the Live reopen reminder, and no raw CLI output before redraw.
At 102×27, changing the tree cancelled approval. Replacing the latest
receipt with another restore to identical bytes also invalidated Undo;
a fresh review recovered the newer preimage. The 60×12 and 78×12
fixtures cover Linux terminals, not desktop notifications.

**D5 · Restore receipt identity (Partial).** Linux debug `8ccab379fca1…`:
17 restore, import, Undo and reader cases plus 60×12 Live and 78×12 Draft
console recovery passed. Blocked previews and results for whole and
selected-path replacement, no-op and Undo. Finished all three operations
before reading their replies in reverse: distinct matching receipts,
none on no-op. Repeated with stderr full on torn Pi history across
Restore, Undo and combined files/conversation Restore. All three warnings
and IDs survived. Local cooperating writers; not a power-loss test.

**D2 · Sealed checkpoint delivery (Partial).** Linux debug `aec61c2fd19f…`:
24 parallel-reader, sealed recovery and managed/verification cases passed.
During ten saturated stdout replies (single/all, managed, external and
mixed verification; paired Create and Reset previews and commits), another
process locked the registry, workspace, history, original and key.
`/dev/full` distinguished lost verification replies from failed integrity
checks. Externally keyed Create and Reset each reported a committed write
on lost output; an independent CLI read verified the resulting sessions.
Synthetic Pi journal and disposable keys only.

**D2/W5 · Checkpoint reports and Reset (Partial).** Linux debug
`a63cddbd5d4d…`: 50 focused CLI, automatic-save and parallel-reader
tests. During the Reset prompt in both Live and Draft, acquired workspace,
history and original locks independently. Cancel, changed settings, new
checkpoint, busy workspace, edited host and interrupted capture preserved
history. Unchanged approval succeeded. Budget and Reset console PTYs
passed. Blocked 17 report/preview/commit replies with a full pipe.
For manual and paired saves with a torn Pi journal, forced `EIO` on
`finish_capture`'s directory sync after unlink: both cleanup failure and
omission surfaced, and the point retained `session_issue`. Blocked then
closed warning pipes released all locks and delivered the save IDs.
No active-session or physical power-loss qualification.

**D5 · CLI review custody (Partial).** Linux debug `6cd72ae88f7e…`:
36 transfer cases, narrow/marked console and concurrent replay PTYs,
`rust-exchange-crash.py` including waiting-prompt drift in both directions.
Independent locks succeeded during Apply, Absorb, Resolve, Undo and
suggestion output. A failed suggestion reply left the private result
intact. At the CLI prompt, cancellation, rename, busy Draft, host or
Draft drift and interrupted capture made no transfer. Another terminal's
confirmed and reversed Apply stayed reversed. Unchanged Apply, Absorb
and Undo succeeded. Cooperating local writers only.

**D5/BAY-19 · Lost transfer replies (Partial).** Linux debug
`55170a383156…`. `bay-reconcile` transfers, `bay-cli` shared_exchange,
Draft Apply/Absorb/exchange and managed conversation controls passed.
`rust-exchange-crash.py` passed 16 interruption and ten stale-review
controls. `/dev/full` on stdout no longer prevented matched protection;
failed stderr with a torn Pi fixture preserved files-only coverage with
and without pre-write capture. Saturated stdout/stderr permitted new
workspace and original locks and receipt inspection before draining.
The narrow and marked exchange PTYs passed. While `bay -i` showed
final confirmation, a second CLI committed Apply or Absorb and undid it,
or committed Undo. The console reported replay without changing either
tree or the receipts. A read-only destination after review showed both
the staging failure and incomplete capture. This does not make the
transfer and promotion atomic across a power cut.

**D3/D4 · Stalled settings readers (Partial).** Linux debug
`d4dd18200bfa…`, 17 focused Draft cases. A prefilled 4 KiB pipe
blocked each reply in `write`/`writev`. An independent process acquired
exclusive registry and workspace locks for a synthetic Pi journal
(Status, Inspect, Verify, Select and Reset previews), named command
status/reset preview, manifest, four Explain variants, managed files,
repair preview and commit, recovery list and copy. Confirmed original
custom bytes preserved and approved bytes installed. No model involved.

**W7/R2 · Trial recovery reader (Partial).** Linux debug `d5750b40dbbb…`,
`bay-execution` Trial frame tests and `bay-cli --test adapter trial_inventory`:
separate capabilities, private sibling, parent rename, busy registry,
child and history locks, missing registration, orphan listener and interrupted
capture. No repair on read. Retrying after fixture cleanup returned stopped.
A two-second sample is not durable proof of custody or writer exclusion.

**R1 · Group replies (Partial).** Debug `722ed8528c01…`:
on a saturated 4 KiB pipe, independent registry and member locks
succeeded during Create, Update, Remove and Backup previews and replies;
List, Show, Writers, Memberships, Check, Observations, Exports and Compare;
and a recovered registry's receipt with and without comparison.
`groups.rs` also tested failed preview and committed selection delivery
on `/dev/full`, retaining the committed UUID without member disclosure.
This used two Drafts and two registries on one device.

**X1/W4 · Verify a local pause (Partial).** Debug `6a3861d27e8c…`:
`rust-palette.py` peer queue verified retirement in a 60×12 terminal
and plain mode without changing journal bytes or displaying offer data.
Changing approval permissions after opening the panel produced a fixed
refresh notice without the registry path. A separate dumb terminal
distinguished no pause, no journal and unavailable verification (busy
lock or damaged marker) without creating a journal. No remote check.

**R2 · Trial lifecycle output (Partial).** Debug `4535adc9d0b5…`:
prefill a 4 KiB pipe, wait for the blocked stdout write, then acquire
independent registry, parent, Trial and applicable staging locks. Create,
Import, Promote, Discard and both cleanup paths released custody before
preview and confirmation delivery. In GDB make the lease directory
read-only at cleanup with stderr on `/dev/full`: Create and Promote
returned the committed UUID, and reviewed staging cleanup succeeded
after permissions were restored. SHA-1 and SHA-256 folderless clone
interruption drills passed with the same scratch lease implementation.

**R2 · Keep both on Trial import (Partial).** Debug `4e66df0b8768…`:
`scripts/rust-trials.py` preserved the divergent Draft, created a
separate result, undid that import and later undid the preceding import.
It refused a changed destination, a competing addition and overly long
restore-stage paths before capture. A nested rehearsal also rejected a
deleted shared input as a new name, an occupied link and a stale source.
Executable mode survived. No automatic conflict resolution or host write.

**R2 · Sibling Trial comparison (Partial).** Debug `ed8ec375a4bd…`:
`scripts/rust-trials.py` compared equal, mode-only, deleted and divergent
outcomes, then matched one import against its conflicting sibling.
Missing or linked second results withheld the full text batch. Separate
disposable checks refused a different parent, different inputs, busy
participants, an expired sibling and reused `origin` after Reset with a
different manifest. A blocked 4 KiB stdout pipe held none of the three
workspace locks. No merge or multi-file import authority.

**W1 · Settings cleanup (Partial).** Debug `f0f212048711…`:
in GDB stop at `bay::workspace::adoption::finish`, catch the following
`fsync` exit and substitute `-EIO`. Both Refresh and Recover reported
visible but uncertain cleanup, with the reviewed generation readable.
Block preview and confirmation stdout on a full 4 KiB pipe; a second
workspace lock succeeded in both cases. Closing the reader reported
commit only for confirmation. This does not simulate power loss.

**W1 · Individual adoption (Partial).** Debug `3b04ce6a863b…`:
a blocked preview and an unanswered dashboard prompt both allowed
another review. A competing adoption, changed proposal or pending
transfer prevented stale confirmation. In separate dashboard and
operator-signature PTYs, adding or removing a private seed destination
after review refused adoption, preserving the intervening state.
Fresh approval installed the absent seed. The signer still holds custody;
these checks do not cover concurrent writers outside Bay's locks.

**W1/W2 · Follower admission (Partial).** Debug `6dbde357c35b…`:
a blocked 4 KiB preview pipe allowed another review of that recipient.
Disconnecting it refused preview. `/dev/full` before admission left
both private homes unchanged; redirecting stdout there at first activation
in GDB returned incomplete delivery with both approved files installed.
Forcibly closing fd 1 inside the process instead was silently accepted
by Rust stdout; this is not delivery acknowledgement. Stale control,
broker and both batch socket markers excluded their owner.

**W4 · Plain Git review (Partial).** Debug `5a87d11dc343…`:
`rust-palette.py` plain and dumb PTYs exercised exact-ID filtering,
empty results and a held checkout with no observation time. A separate
dirty synthetic GitHub checkout appeared without filename, contents or
URL. The next Plan still targeted the previously selected sibling.
No fetch or claim about current upstream state.

**W5 · Linux capture queue (Partial).** With the host queue limit
unchanged at 16,384, paired renames filled one private inotify queue.
After draining all 16,384 named events, the remaining header-only
overflow still invalidated capture. Watch-loss and late edits passed
separately. This checks the publication gate, not a filesystem snapshot.
Rehearse on Linux with a queue limit of 1–65,536:

```sh
cargo test --locked --offline -p bay-history --lib -- --include-ignored checkpoint_rejects_a_lone_queue_overflow change_watch_invalidates
```

**W2/R1 · Tool bundle publication (Partial).** Debug `e034fcaded45…`:
five GDB interleavings at successful `renameat2` return changed an
executable, changed the manifest, added a file, substituted an identical
directory or replaced its parent. All withheld the receipt, preserved
the destination and returned the approved manifest pin. Ten focused
tool and recipe tests passed. Keep the parent quiet: a simultaneous
sibling change can also invalidate the final directory check.

**W2 · Tool publication diagnostics (Partial).** Debug `7bddac232842…`:
after a Pi slot removal in a disposable registry, returning EIO from
the directory sync under GDB reported visible but unconfirmed storage
and the exact workspace UUID. Repeating the confirmation failed.
`/dev/full` after Add and Remove instead reported committed changes;
inspection matched each proposed pin set. Not a power-loss test.

**W2/W5 · Shared tool accounting (Partial).** Debug `e6af475c07fc…`:
ten targeted Draft tests passed. Prune rejected nine dangling runtime or
custody markers and an active hold in quarantine. List, preview and
receipt allocation matched filesystem block accounting, including a
successful unlink with the executable still open. No free-space claim.

**W4/R2 · Trial comparison custody (Partial).** Debug `445e617914de…`:
`rust-trials.py` refused a dangling transfer hold on either workspace.
With a 64 KiB comparison blocked on a 4 KiB pipe, both exclusive locks
were available. The pending report retained the original bytes; a new
comparison showed the subsequent edit.

**W7 · Explicit Trial input (Partial).** Debug `0a84b5d19e73…`:
`rust-trials.py` verified default EOF, binary round-trip, exact 8 MiB
digest, over-limit and terminal refusal before registration, replay
versus changed bytes, and a pipe held open through expiry during a
separate run. Releasing EOF after expiry created no receipt or file.
This is bounded input collection, not interactive streaming.

**W4 · Interactive Trial results (Partial).** Debug `87f67c9bdcc6…`:
`rust-palette.py` Trial review and `rust-trials.py` exercised both PTYs
with empty, single, four and five-operation inventories. They showed
exit and truncation without command or output markers. At five, both
views offered the child-specific command and omitted every run ID.

**W4/R2 · Trial results (Partial).** Debug `1c817369606c…`:
`rust-trials.py` found an automatically assigned ID across two pages,
reported running, cancelled, truncated and lost outcomes, kept sibling
results separate and withheld missing or mismatched receipts.
Malformed names and invalid limits failed. `rust-vm.py --case verdict`
also passed. This is a live inventory, not an ordered event log.

**W3 · Trial dashboard (Partial).** Debug `a9ad7c1918f5…`,
`rust-palette.py` Trial PTYs: graphical and plain views showed the
selected parent's recovery command and promotion fence, suppressed
recovery advice under contention, and left the socket for host recovery.
After recovery the original inspection output matched byte for byte.

**W3 · Adapter admission (Partial).** Debug `709aa0f2b974…`: all 26
adapter tests passed, including refusal of regular files and dangling
links at each runtime endpoint. `rust-trials.py --relay` left four
individual stale sockets in place on refusal, without a new operation
record or project write. Explicit host recovery restored admission.

**W3 · Trial recovery visibility (Partial).** Debug `c6cb6b5347dd…`,
`rust-trials.py --relay`: Inspect and List both suggested child-specific
recovery after controller and checkpoint cuts and independently for each
of four abandoned sockets without a scope. Observation preserved evidence;
explicit recovery cleared the hints. Neither a held history write lock
nor a running child produced a recovery instruction. Sibling status
remained stopped. This is a point-in-time observation, not admission.

**W3/R2 · Trial recovery (Partial).** Debug host
`6ab010ddcf4acb388e39b97edb9f3958806369b90773bd5e1b1b46667e723813`:
`scripts/rust-trials.py --bay target/debug/bay --relay` under delegated
cgroups ran simultaneous siblings, refused busy recovery, killed one
controller, cleared abandoned listeners with isolated emergency Stop,
then cut another controller at history index publication. Inspect left
cleanup pending. A blocked submission wrote neither journal nor result.
Two `trial recover` calls verified the same two points, retained the
result and lost receipt, and permitted a fresh operation. Parent withdrawal
blocked the sibling. No inference or upstream connections; not a model
or release qualification. Ordinary Trial drill, focused broker, adapter
and Draft tests, Clippy and Dylint passed.

**W3/D2 · Managed relay retirement (Partial).** Linux debug
`f1466aa1b5c7…`. The interrupted clone runs below also cut the controller
under Balanced and Restricted before switching Off. Both emergency
retirement and ordinary history reconciliation removed abandoned relay
and control sockets before fresh shell access. The first run exposed
a stale control socket after emergency cleanup; the fixed CLI retired
it in the preserved disposable registry. Three emergency and 24 broker
tests, `rust-restricted.py`, CLI and broker Clippy/Dylint passed. This
does not discover old `/tmp` listeners or revoke upstream credentials.

**D2/R3 · Folderless clone (Partial).** Linux debug `79086f19d508…`,
`scripts/bay-delegate python3 -IBu scripts/rust-clone.py --bay target/debug/bay --interrupt`.
Both SHA-1 and SHA-256 Process clones passed in fresh disposable
registries. After withdrawing the local fetch route, verified no grants
or binding, reviewed network Off, checked branch, upstream and clean
index, then saved the checkout. Controller loss preserved flushed
tracked, untracked and private-home edits without creating a Stop.
Reentry and normal Stop kept those edits. All three extractions matched:
empty Beginning, first checkout and final Stop. No further requests
reached the fixture service. Not a remote forge or hardware-loss test.

**D2/R3 · Unlimited non-Git recovery (Partial).** Linux debug
`79086f19d508…`, runsc `22d81b723a1b…`. Repeat the default rolling
command below with `--unlimited`. Process, Container and gVisor each
preserved two identical manual saves with duplicate labels, a distinct
explicit Stop, and Frequent Open and Stop alongside Beginning. All six
extractions per provider matched independent inventories. Ordinary
Manual Stops added no points. A controller cut preserved a stopped
operator rename and deletion plus newer flushed shell changes and a
private note. The separately edited host stayed unchanged. The default
Git rerun also passed on all three. This is not a folderless clone,
native journal, attachment or host power-loss proof.

**D2/R3 · Reviewed guest identity (Partial).** Linux debug `79086f19d508…`.
Both guest cut runs passed and cleaned up. Each blocked `S` and `C`
while recovering a real incomplete install. On stopped disposable
workspaces, a 130×30 PTY also confirmed both actions after substituting
a different offline disk UUID with unchanged Manual history. Both
refused without changing custody or history. A live replacement boot
outlasted the review window; the offline test isolates the identity
check, not same-disk reboots. The combined runner timed out after both
guest results; `rust-console.py` passed separately. CLI Clippy and
Dylint passed.

**D1/W7 · Guest attention (Partial).** Linux debug `38a99c5d50a5…`,
both guest interruption cases below. With current preferences, active
guests passed without alerts. After a project swap both compact JSON
and desktop snapshots raised attention; the 110×30 PTY showed
`Finish Stop` under the Attention filter and opened recovery guidance.
Six focused Draft and adapter tests covered pending settings during a
busy operation and legacy versus negotiated readers with Git withheld.
`rust-resources.py` passed its resource, traffic and display checks
without a memory controller. CLI and execution Clippy/Dylint passed.
Not a desktop graphics or cross-host acceptance run.

**D1/R3 · Guest recovery guidance (Partial).** Linux debug `352077881de4…`,
both interrupted guest commands below. Plan and Status pointed to the
same plain Stop at all eight cuts. At each first root swap a real
110×30 PTY opened Next open and checked the exact workspace ID and
warning against adding `--checkpoint`. Both guests then switched to
Manual, failed explicit capture on a FIFO, reopened for repair and
verified the renewed explicit save. Four targeted Draft tests passed,
including busy versus abandoned custody, operator priority, withheld
Git and unreadable records. Clippy and Dylint passed. This checks local
custody, not independent recovery from missing provider storage.

**D2/R3 · Interrupted guest Stop (Partial).** Linux x86-64 debug
`330d4a2bbea5…`. Run the two rolling guest commands below with
`--case cuts-microvm` and `--case cuts-fullvm` and GDB installed.
Each guarded run killed the Stop client after project exchange, home
exchange, history index publication and committed custody publication.
All eight cuts fenced Start and a change to explicit Stop. Normal retry
kept exactly one machine-bound Stop event, completed collection, removed
staging and passed every retained extraction. The initial raw index
comparison failed because collection legitimately clears `collect`;
the final check permits only that change after publication. Temporary
homes removed. These tests interrupt a process, not power to the disk.

**D2/R3 · Cold guest Stop (Partial).** Linux debug `330d4a2bbea5…`,
`python3 -IB scripts/rust-vm.py --bay target/debug/bay --case rolling-microvm`,
then `--case rolling-fullvm` with the paired Q35 boot directory. Both
guarded runs passed four normal Stops and five distinct guest boots.
Cycle four synced newer work before emergency shutdown. Reentry recovered
the project and home marker; no extra Stop appeared. Both duplicate Stop
forms refused and every retained extraction matched the dirty Git oracle.
Both temporary homes removed. The three host-supervised rolling cases,
targeted Draft custody tests, Clippy and Dylint also passed. No claim
about unsynced data, real power failure or a separate physical machine.

**D2/R3 · Default rolling history (Partial).** Linux debug `9745d70e0172…`,
runsc `22d81b723a1b…`. Run `scripts/bay-delegate python3 -IBu scripts/rust-rolling.py --bay target/debug/bay --runsc "$BAY_RUNSC"`.
Process, Container and gVisor each passed four detached PTY edits, four
ordinary Stops and four duplicate refusals on a dirty Git Draft. Each
verified extraction matched external file hashes, modes, links, empty
directories and Git metadata. Killing the verified supervisor before
Stop four preserved newer work and the home marker without adding a point.
Each ended with protected Beginning and the latest three Stops. Original
edits stayed independent. Temporary registries removed. Controller loss
is not host power loss or a guest recovery test.

**W3 · Named route inventory (Partial).** Linux debug `9745d70e0172…`.
`cargo test -p bay-cli --test draft -- reviewed_route_withdrawal account_grants policy_audit route_review`
passed five cases, plus Clippy and Dylint. A malformed policy gave a partial
report with the other registration intact. Removing a binding did not hide
its saved routes. Withdrawal cleared the exact selection but preserved a
case-distinct sibling. Local saved approvals only, not active leases.

**W3 · Reviewed named route withdrawal (Partial).** Linux debug `d8ea642557ea…`.
`cargo test -p bay-cli --test draft -- reviewed_route_withdrawal account_grants`
passed with disposable registrations. Reordered UUIDs worked; missing,
replaced and case-distinct routes did not widen selection. An account
confirmation failed even when both filters selected the identical grant.
Focused broker expiry and withdrawal cases, Clippy and Dylint passed.
These are local policy changes, not cancellation at an upstream provider.

**W7 · Transfer launcher limits (Partial).** Linux debug `c48df0f5c962…`.
`bay-execution` progress, `bay-transfer` resume and transfer cases,
`bay-cli` adapter transfer tests, `scripts/rust-adapter.py`,
`scripts/rust-settings-crash.py --transfer`, Clippy and Dylint passed.
The client recovered the same ceiling and pace on reconnect, distinguished
explicit null from missing, zero or positional data, and refused unrelated
pipe types and transfers. This inspects a launcher, not a remote lease.

**R1 · Repair inventory (Partial).** Linux debug `74ad6e93607d…`.
`cargo test -p bay-transfer --lib -- resume:: workspace::tests::transfer::`,
`scripts/rust-settings-crash.py --transfer`, Clippy and Dylint passed.
The read-only preview separated damaged chunks around an intact middle,
included a matching torn prefix, and reported no gaps for complete staging.
The fragment test checked the end of range 32 and two omitted runs.
The map is local, not a verified remote inventory.

**X2 · Bounded private replay (Partial).** Linux debug `6570184f0278…`.
Run `cargo test -p bay-catalog --lib -- defra::tests:: service_use_requires`
and the two opt-in private service tests in the catalog crate instructions.
Thirteen selected cases, v0.20.0 refusal, both disposable native stores,
Clippy and Dylint passed. A scoped limit of one reported one added,
one verified and 24 remaining. A global limit of two left 22 gaps.
Both stale previews kept the limit in the recovery command. A changed
limit and same-count wrong remaining set failed. Fresh previews completed
replay and restored verified queries. Local projection only, not a bound
on traffic or independent-machine replication.

**W7 · Pinned publication pipe (Partial).** Linux debug `b1a83fda8377…`. The Rust client and `scripts/rust-adapter.py` exercised `transfer_publish_v1` with conflicting handshakes, short staging, wrong offsets, unexpected input, mixed authority, lost replies and verified replay. The restricted client published an already staged archive without allowing new payload writes. Focused transfer, adapter, sync-interruption, Clippy and Dylint checks passed. No distributed handoff or ownership claim.

**R1 · Publish-only Resume (Partial).** Linux debug `e2f2f9994343…`. Targeted transfer and adapter tests, `scripts/rust-adapter.py`, `scripts/rust-settings-crash.py --transfer`, Clippy and Dylint passed. Short, damaged and occupied targets refused publication. Repeated publication preserved the inode and copied zero bytes. Failed staging sync left no destination. Displacing the journal during directory sync withheld success even when the file was already visible. Local storage only.

**R1/W7 · Hold publication (Partial).** Linux debug `1dd9955f8732…`. 25 transfer tests plus the pinned progress and observer adapter tests passed. A one-chunk and multi-chunk copy, including repair after damage, reached `staged` without a destination. The restricted pipe refused publication after reconnect; a separately authorized launcher published the same bytes. `scripts/rust-adapter.py`, `scripts/rust-settings-crash.py --transfer`, Clippy and Dylint passed. A local archive copy, not a two-device custody transfer. `--stage-only` is an invocation limit, not a durable policy.

**R3/W4 · Historical switch effects (Partial).** Linux debug `7bd1bbd65676…`. `scripts/rust-restricted.py` exercised the **T** timeline after actual Draft → Live and Process → Container transitions. Both displayed one point at risk, the cleared route count and exchange loss without the private route name, paths or point ID. Targeted migration tests covered inconsistent receipts and a finite byte budget with zero rolling-limit losses. `scripts/rust-operator.py`, Clippy and Dylint passed. No claim of archive availability or of actual bytes reclaimed.

**X1 · Cancel and Reject preview (Partial).** Linux debug `347a70369054…`. Focused `bay-peers` cases checked roles, delivery-time expiry, redaction across private outcomes and immediate cancellation. CLI Draft and Live file cases and the `peer_queue` PTY drill in `scripts/rust-palette.py` covered both preview spellings, conflicting flags, lost output and later receipt. Clippy and Dylint passed. Local offers only; no distributed recall.

**W5 · Local conversation key status (Partial).** Linux debug `205ba5650290…`. `scripts/rust-resources.py` checked the running Resources pane and plain recovery report. `scripts/rust-settings-crash.py --recovery` and `--rotation` exercised interrupted first saves, missing custody, installation and rotation, including loss of the key directory. `scripts/rust-vault.py --storage-only` distinguished incomplete encrypted recovery from missing custody. Focused Rust tests including unsafe metadata and malformed proofs, Clippy and Dylint passed. This indicator deliberately cannot distinguish a wrong key of the right size. Verify the specific point.

**W1/W4 · Folder choice (Partial).** Linux debug `147166297a0e…`. `scripts/rust-palette.py` exercised the empty plain console, two bindings, an explicit selection different from the saved default, no filter matches, Draft → Live → Draft and directory replacement. `scripts/rust-console.py`, focused opening and shortcut tests, Clippy and Dylint passed. These checks cover selection, not runtime readiness.

**W4/R3 · Compare barriers (Partial).** Linux debug `f59a2bd99de5…`. `scripts/rust-palette.py`, `scripts/rust-console.py` and `scripts/rust-restricted.py` passed. PTYs exercised the picker, 40/54-column **X** and End, plain comparison with broken local TOML, and an exchange-enabled Container with a different proposed image. The warning covered rebuilds and the display omitted both pins. Fourteen targeted tests, Clippy and Dylint passed. No provider is launched by this comparison.

**W5/X1 · Signed custody changes (Partial).** Linux x86-64 debug `a353d47f6c45…`. `scripts/rust-operator.py` exercised signed recovery and fresh rotation. With `--races`, GDB interrupted an unsigned rotation after intent publication. Installing a Settings gate required a new signed review. Wrong and stale approvals left the old key installed. Only the replacement authenticated the next point. Focused Rust tests, gocryptfs storage, export, recovery and rotation drills, Clippy and Dylint passed. Disposable software keys only.

**W5/X1 · Raw conversation key export (Partial).** Linux debug `4f4b347d470c…`. `scripts/rust-operator.py` used a private PTY and disposable Ed25519 keys. A direct Pi backup authenticated its checkpoint; an inherited backup required the shared signer, original-only signer or both distinct signers as configured. Unattended, replayed, wrong-source and removed-signer approvals failed. Focused Rust tests, gocryptfs remount, key crash and rotation drills, Clippy and Dylint passed. The Bay prompt is not protection against direct reads by the registry owner.

**W5 · Cold first-key retry on gocryptfs (Partial).** Linux x86-64 debug `66f134eabaaa…`, gocryptfs 2.7.0. `scripts/rust-vault.py --storage-only` killed first capture after writing only the proof, remounted, verified the surviving proof, retried with a fresh key, killed again and remounted. The complete staged key retained its proof through publication and authenticated the conversation before and after registry copy. Optimized Python was refused. These were process interruptions with orderly unmounts, not power failures.

**W5 · Interrupted first key staging (Partial).** Linux debug `66f134eabaaa…`. `scripts/rust-settings-crash.py --recovery` killed first capture with a complete staged key before directory publication. Empty, partial and conflicting replacements remained untouched. A late `key.next` caused files-only capture until removed. After further sync failures the original inode authenticated a new checkpoint. Targeted Rust tests, gocryptfs storage drill, recovery, export and rotation cuts, Clippy and Dylint passed. The pre-publication kill ran on local storage, not FUSE. This does not identify or remove pre-existing random scratch directories.

**W5 · First conversation save (Partial).** Linux debug `48812bfa470b…`. `scripts/rust-settings-crash.py --recovery` interrupted directory syncs twice each for `session-keys` and `key-identities`, then once for the registry. Five files-only checkpoints reported a key issue; all retained the proof and key inode. A fresh capture verified the encrypted synthetic Pi journal. Focused Rust tests including a mismatched proof, export, recovery and rotation cuts, gocryptfs storage drill, Clippy and Dylint passed. This covers post-rename durability, not power loss.

**R3/W5 · Transition retention (Partial).** Linux debug `f1f8bc752c63…`. `scripts/rust-restricted.py` reviewed Draft → Live and Process → Container with and without an extra save. With retention one, replacing the queued checkpoint invalidated confirmation before backup. Fresh receipts named the expired checkpoint and counted the cleared network requirement. The journal preflight test covered escaped JSON, maximum mode stamps, exact reserve and one-byte overflow. Targeted migration tests, `scripts/rust-operator.py`, Clippy and Dylint passed. This is not a prediction of final byte-budget eviction.

**R3 · Barrier comparison (Partial).** Linux debug `5a539dccc7fb…`. Thirteen configuration and migration tests plus `scripts/rust-restricted.py` and `scripts/rust-approvals.py` passed with Clippy and Dylint. Compared five providers including inherited VM policy conflicts, nested entry, changed preferences, Live and same-provider rebuilds. This is static planning, not proof of an installed runtime or a qualified migration route.

**R3 · Lost transition replies (Partial).** Linux debug `63b9d038b227…`. `scripts/rust-operator.py` sent signed Exchange enable, Remap, Draft-to-Live and Process-to-Container confirmation output to `/dev/full`. Each diagnostic identified the committed receipt by UUID and generation. Both backup pins matched the archive bytes. Targeted Rust transition tests, `scripts/rust-restricted.py`, Clippy and Dylint passed. This tests reply failure after publication, not a power cut.

**W5 · Conversation recovery on gocryptfs (Partial).** Linux x86-64 debug `eb3fd5b34683…`, [upstream static gocryptfs 2.7.0](https://github.com/rfjakob/gocryptfs/releases/tag/v2.7.0) SHA-256 `4c0fd01fe8f79bfb5e719a280efbd71493a46d01dabfeefb6b79a8022bba3d92`. `scripts/rust-vault.py --storage-only` reproduced `EOPNOTSUPP` for anonymous recovery before the fix. The private namespace drill verified a synthetic Pi journal in a copied vault with the source withheld, external backup after local key loss, interrupted publication, stale review refusal, prefix recovery and refusal to acknowledge substituted bytes. A substituted file can still land on disk: keep the independent copy and inspect custody. Ordinary export/recovery and rotation cuts, seven focused Rust tests, Clippy and Dylint passed. Not an independent machine or native Pi turn.

**W5 · Anonymous conversation key export (Partial).** Linux x86-64 debug `7dc986ab875d…`. `scripts/rust-settings-crash.py --recovery` ran all five cuts below for both export and recovery. A backup was either absent, a preserved collision, or the exact mode-0600 copy. Each completed backup authenticated its selected session. Custody ancestor checks, focused key and Draft tests, Clippy and Dylint passed. The destination was local `/tmp`, not removable media.

**W5 · Anonymous conversation key recovery (Partial).** Linux x86-64 debug `753a0a869b19…`. `scripts/rust-settings-crash.py --recovery` injected an anonymous-open failure, killed recovery immediately after open and before link, introduced a colliding key, failed the final directory sync and exercised interrupted ancestor creation. Each recovery verified one managed conversation. The allocation fault used an invalid directory descriptor, not a filesystem compatibility test. Targeted key and Draft tests, Clippy and Dylint passed. This does not qualify initial generation, export or encrypted FUSE mounts.

**D4/W4 · Shared command receipts (Partial).** Linux debug `8193df12636d…`. The signed operator drill checked default and named aliases, same-generation scope changes, different directories, private inspection after an interrupted receipt and argument redaction. Native selection and exit-state checks, targeted Draft/parallel readers, Clippy and Dylint passed. A receipt cannot establish application effects.

**W4/W7 · Service route deadlines (Partial).** Linux debug `cd581660ebb1…`. `scripts/rust-routes.py` used a 2s grant to check expired cleanup previews in 40- and 80-column pagers and plain mode. Each displayed command produced a scoped preview without changing policy files. The runtime drill, five access tests, broker expiry test, Clippy and Dylint passed. Counts include withheld grants. No live provider call.

**D4/X1 · Managed-file repair approval (Partial).** Linux debug `f576d2ac2362…`. `scripts/rust-operator.py` verified signed and missing-file repair, preservation of the latest edit, stale review refusal, wrong key, gate removal, a key installed during dashboard confirmation, and UUID-specific recovery after lost stdout. `scripts/rust-routes.py`, the two targeted Draft recovery/export tests, Clippy and Dylint passed. Disposable host keys only. Repair copies remain host-only plaintext.

**D4/X1 · Signed entry changes (Partial).** Linux debug `91ceabfb260a…`. `scripts/rust-operator.py` exercised OMP and Pi selection/reset with synthetic journals and disposable PTY signatures. Unattended attempts, wrong signatures, replay and journal changes refused. Named command reset refused changed claims and witnesses, preserved exit evidence with a directory witness and recovered a witness-only interruption. Targeted `bay-entry`, Draft and parallel reader tests covered relocation, replacement, ordinary selection, verification and observation. Clippy and Dylint passed. No real agent turn or external signer. The trusted host must keep external writers stopped.

**W7 · Deadline-only reader (Partial).** Linux debug `31786866b6cb…`. Opened `bay adapter deadlines UUID` on a disposable Balanced Draft. Across grants lasting 3h, 1h and 2s, the same pipe reported (expired, expiring) `0,2` → `1,1` → `0,1` after withdrawal. Broker tests covered both inclusive endpoints; client and adapter cases covered binding, age, impossible counts, malformed policy, redaction and denial of other actions. Account inventory, Clippy and Dylint passed. Not evidence of provider access or live lease health.

**X2 · Audience-specific Git review (Partial).** Debug `fca5a452420b…`. Two local Drafts exchanged one historical Git review flag. No upstream, matched tracking and later edits produced the expected flags. Missing, superseded, split and non-repository samples, mismatched locks, pre-release receipt, injected results, wrong types, future and expired peer seconds and replay were refused. Both private outcomes left identical receiver capacity at the 256 KiB boundary. The isolated DefraDB.rs service rejected a stale projection and matched the signed local flag after rebuild. Fourteen focused tests, native replay, Clippy and Dylint passed. Not independent witnessing, network replication or two-device qualification.

**W3 · Expired route batches (Partial).** Debug `9e55fccbb454…`, three disposable Balanced workspaces. A second deadline crossing between preview and confirmation invalidated the batch before any withdrawal. Busy policy, duplicate UUIDs, empty or excessive selections, mixed selectors, missing matches, replaced policy and replay refused. Reversed UUID order succeeded on fresh review; unexpired and unselected grants survived. Broker expiry, account and audit tests, SHA-1/SHA-256 WIP drills, Clippy and Dylint passed. No real account or provider exercised.

**W4e · Shared command reference (Partial).** Linux debug Iced `cc86f56f01a1…` and WebKit `4552f870e440…` ran offline in private Xvfb against the same synthetic watch stream. Selected the second duplicate by keyboard, filtered the five examples by `history retained`, kept the UUID through reorder, cleared a miss with Esc and reopened. Rename and removal dismissed the guide; Ctrl+K could not open on a missing selection. Visually checked intermediate Page Down/Up results at 600×340 in Iced, including wrapped recovery warnings. Separately ran each example against a disposable stopped Draft. Model and desktop snapshot tests, both desktop builds and Clippy, model Dylint passed. No controller access, non-Linux or assistive-technology qualification implied.

**X1 · Receiver signature and interrupted transfers (Partial).** Debug `bbb4a9ceb59977079f9f2fcc5434ca65328bc5b4203624a51d0c4edbc12905b8`. `scripts/rust-operator.py` with disposable PTYs exercised signed file addition, replacement and deletion in Draft and Live. Reusing release consent, unattended confirmation and concurrent changes failed. Inserting a receiver transfer hold during signing retired each offer; removing it restored neither preview nor acceptance with a fresh signature. Peer change and receipt recovery, CLI file and Undo cases, Clippy and Dylint passed. Trusted host account only.

**X1 · Signed outbound peer release (Partial).** Debug `17128dd5e9ca9932cff60d72dafe2e6edf7c668b30db53e02412a16fb4e5bbe2`. Disposable operator PTYs proved exact sender approval, wrong key, replay, removal during challenge, concurrent cancellation, withdrawal despite broken signer and refusal after interrupted settings reverted to the same generation. Peer journal reported revocation. Focused peer, Draft/Live file tests, Clippy and Dylint passed. Not a signature on automatic device traffic.

**X2 · No implicit whole-journal replay (Partial).** Debug `84621e0995c90d54618505be7d77c21688bfe937d4b0bd4fc3c46c6d4d3d729c`. Catalog service and replay controls, pinned v0.20.0 **refusal**, both isolated native DefraDB.rs projection stages, Clippy and Dylint passed. Missing or malformed approval was refused before service access. Confirmed replay required the exact scope, journal and gap set. The fingerprint lookup ignored an unrelated projection gap but refused a later unprojected non-identity event for its own workspace. A plan ID is not operator authentication or remote service attestation.

**X2 · Device fingerprint history (Partial).** Debug `b3082ef5a60445c63bf0ab45279a98cd98d2d8c85fccae23b561546c71495bc7`. Signed operator drill queried two generations in each of two registries, refused zero and absent generations, and matched the corresponding timeline rows without disclosing other fields. Focused catalog tests rejected a conflicting key even after the original reappeared. Both native private DefraDB stages, stale rejection, post-replay equality, Clippy and Dylint passed. Not evidence of possession or a live peer.

**X1 · Reviewed verdict-only return (Partial).** Debug `20b29d321c0f620f8df34bda892038997d483b910784a8f86f592a818052d8c8`. `python3 -IB scripts/rust-vm.py --case verdict` passed under the resource guard: cold microVM → Process note, then independent pass, fail and cancelled Trial reports in reverse. No guest boot, remote network, log or Trial identifiers in the result payload. Both streams truncated separately, timeout, in-flight execution, unrelated parent, arbitrary text, premature receipt, replay and new disclosure after discard refused. A sealed historical report survived discard. Five focused peer tests covered all ceiling pairs, expiry at preparation, byte limits, busy guest custody and revocation; registry sweep isolation, Clippy and Dylint passed. The initial fixture used an unrecognized cleanup name; the corrected drill uses the existing Draft allowlist and checks Trial shutdown too. Not attestation of a specific check or a production release.

**X2 · Peer identity observations (Partial).** Linux debug
`59760ac4cdaa1474960ba49c8a622398dc56f5b8c770ec010fc3c0415c8904de`.
Three catalog, 22 peer and nine Draft tests passed. The signed pairing
drill compared both fingerprints with the local public keys. Missing
identity, paused access, lower generations and same-generation replacement
failed; rollback refusals preserved catalog entries and peer custody files.
Both native private DefraDB stages passed, including a v11 timeline
returning only sequence 28 of 29. Not a succession or pairing protocol.

**X2 · Profile head before an incident (Partial).** Linux debug
`55063c5c122cf62ab3e4cb2da3d0fb6671ee26ec00f97a668ccc2a85953f06a1`.
Seven selected catalog tests and both private DefraDB stages passed.
A missing later projection record blocked lookup at sequence one;
replay restored parity. A published head did not count as approval.
No live channel or device synchronization involved.

**X2 · Scoped replay reviews (Partial).** Linux debug
`9f77cf5a94e529fb56b211f478dfed252fafb0e3a1b52acef7cf8f9ff45c8d5c`.
Twelve catalog tests and both stages of `private_defra_scoped_projection`
passed. Two private DefraDB instances exercised 25 and 26 signed records,
independent scoped approvals, an unchanged sibling plan after replay and
an empty final gap report. One host, query-only preview, no peer release.

**R1/W1 · Effective operator comparison (Partial).** Linux debug
`f122ef36de01ca5bba223582bbca3d4ba50e19399dde1e9fdb57e37cf74c5958`.
`scripts/rust-operator.py` compared a local Start pin to a registry
requirement on a different UUID. Missing, moved-role, conflicting and
changed pins failed. A missing sibling blocked full inventory but not
targeted recovery. A missing target, Trial UUID and `/dev/full` failed
cleanly. Two disposable registries, not independent machines or a restore.

**W3/W4 · Redacted deadline notifications (Partial).** Linux debug
`102c2b4db5bca92cc5b89767a638f5bf0c947f91a6e24fe4cf70f4578f238ae0`.
`BAY_TEST_PRIVATE_DBUS=1 python3 -IB scripts/rust-operator.py --bay target/debug/bay`
checked exact fixed payloads for upcoming, expired and incomplete scans on
isolated buses, silence for no matches, missing bus and stalled authentication
with JSON preserved and the helper socket closed. Two Draft tracking tests
passed. This checks notification delivery, not desktop rendering.

**W3/X1 · Signed verification and record validation (Partial).** Linux debug
`95589ef76fd117847d4ca32b976ea3f2cd0456c34bb47d803301f488025f6dc8`.
Six unit and twelve sealed integration tests passed. The native age PTY
drill rejected identity reuse, symbolic links and permissive modes.
A wrong signer and an edited record left eight attempts; approved false
and true responses left six, with no record canary or path in the terminal.
Local host validation only.

**W3/X1 · Signed sealed disclosures (Partial).** Linux debug
`d49ea1371e3b8492e8af13b4db85e49925f95a1daeaa1cf73e743366a930c015`.
Twelve sealed tests including native age controls, two Draft kit tests
and `scripts/rust-operator.py` with `BAY_TEST_AGE_DIR` passed. Wrong
signer, replacement and missing terminal left disclosure history unchanged.
Signed capture, ciphertext export and kit publication succeeded; withdrawal
remained available with a malformed key. Host-only, not a guest reader.

**W3 · Saved grant deadlines (Partial).** Linux debug
`5ed7be5b3822536c0c2b7fd125f6c5526ef8042ce6a9d374ef60e60f0140b317`.
Four broker and four Draft controls plus `scripts/rust-operator.py`
checked the inclusive deadline, direct and withheld routes across UUIDs,
a foreign policy alongside a valid expired record, field redaction and
a clean scan after withdrawal. Saved state only; not provider availability.

**W3 · Expired grant withdrawal (Partial).** Linux debug
`709106628b3bdd04186f012477476aca35e0fbb510cf72731a3d864947f7b40e`.
Four broker and four Draft controls plus `scripts/rust-operator.py`
covered elapsed and future deadlines, no-match first review, malformed
records, a copied foreign policy and emergency withdrawal. A managed
one-second grant expired; its withdrawal recorded revocation while
retaining the eligible route. No provider requests or personal accounts.

**X1/R1 · Registry operator inventory (Partial).** Linux debug
`07d4e2eaa525aec46f803cfd2e64369dd57b6cc69816ff259082ce39d439c5e5`.
Five registration/operator regressions and `scripts/rust-operator.py`
checked two independent signing roles, redundant pin loss, no inventory
output on mismatch, corrupt and conflicting pins, Trial exclusion and
rename continuity. One disposable host registry, not external custody.

**W2/R1 · Offline tool receipts (Partial).** Linux debug
`c26e7cba09f72146748f3b0b09d07ef765d4dbdbbc02c005deeab5aa23344df3`.
Ten Draft tool controls passed. `/dev/full` interrupted Bundle, Restore
and Prune replies. Independent bundle validation, shared object verification
and inventory confirmed the effects. GDB simulated EIO on the second
Restore fsync return: Bay reported uncertainty and the restored bytes
verified. No actual power loss.

**W2/X1 · Signed tool changes (Partial).** Linux debug
`62f16d9740f365e1c9726a385eabfd4905e0aa285c4cf6358fa0b754ef8a99b8`.
Eight Draft recipe/tool tests and `scripts/rust-operator.py` passed
for signed add, replacement, offline installation and removal. An
installation revision changed during signing, a replaced key and an
unsigned retry were refused. Lost replacement and removal receipts were
reconciled against installed pins. Synthetic ELF artifacts, not an
agent version compatibility test.

**X1/W4 · Signed opening defaults (Partial).** Linux debug
`f75f7f0b5d50e78d529622a1d1a7abe722afb7af9c3330c5ff15dec394fdec3a`.
Six shortcut regressions and `scripts/rust-operator.py --races`
passed. Two separate keys approved redirection. Wrong second signature,
a new sibling and a late transfer hold on the first signer left the
old default selected. Clearing restored ambiguity. One host account.

**X1 · Operator key recovery (Partial).** Linux x86-64 debug
`94cd3f7c57724e9054b1a0cfc1a268fca965fd02963045f0caf66631b5636d2f`.
`scripts/rust-operator.py --races` exercised install and removal with
registry writes denied, GDB reporting EIO at directory fsync return
after rename or unlink, and receipt output to `/dev/full`. `bay plan`
distinguished unchanged from already visible state. These are simulated
I/O failures, not power-loss durability evidence.

**X2 · Policy generation lookup (Partial).** Linux debug
`ae09eb08f1b130affb67293fa2522ba9cc73e5b7cbb6c9f15e1f6a852c2e0f6c`.
Five catalog and nine Draft controls covered conflicting signed locks,
repeated observations, unrelated UUIDs, pending edits and invalid inputs.
`private_defra_scoped_projection` rejected stale policy evidence and
matched historical policy after replay of separate policy and staging
events on a disposable local service. Not multi-node replication.

**R2/W4 · Trial admission visibility (Partial).** Linux debug
`e91d3ee720e22a9c6ee6672b5ce039a0cd4258299fa4a927c78f8a06a95721d8`.
`scripts/rust-operator.py` compared `trial list`, `trial inspect` and
the console for a gated parent and malformed parent and child keys.
All blocked unattended execution. Three adapter controls and
`scripts/rust-palette.py` `trial_review` passed in graphical and plain
terminals. No remote placement check.

**X1 · Operator key lifecycle (Partial).** Linux debug
`0f38fc74f5000077a1ec197379c138b27ab9979b3b673ecd42f9ae51e2f6e163`.
`scripts/rust-operator.py --bay target/debug/bay --races` used independent
disposable Ed25519 keys in one account. Initial possession, separate
settings/current/replacement signatures, wrong signer, substituted PEM,
removal and active timer refusal passed. GDB stopped a real Trial before
spawn and a grant before broker publication. Concurrent signed key
changes failed, the admitted operations completed and the grant was
withdrawn. Six pipe, four adapter and four grant regressions passed.
Registry owner remains trusted; not hardware-backed authentication.

**BAY-24 · Recovery receipt counts (Partial).** Linux debug
`39b06d54345f412b70672ff3a4581b9412ff2cf42c3b44792771556d6e035c63`.
`scripts/rust-palette.py` functions `narrow_recovery`, `history_reset`,
`narrow_exchange` and `marked_exchange` passed. Restore and Undo showed
one and two receipts in History, Storage and Reset preview at 60×12
Live and 78×12 Draft. Apply and Absorb showed one and three planned
writes. Paired reset regression checked zero receipts.

**W4/X1 · Rename review (Partial).** Linux debug
`fa1c5759697e990d44ec751a1da1e6a5f2731d2298cf4dccbddfe9d465d64654`.
`scripts/rust-operator.py` rejected unattended changes, an edit during
signing and stale replay. CLI and console **N** renames preserved the
UUID and scoped key. Unchanged name required no new signature. Group
membership and one-use fork review regressions passed.

**X1 · Workspace-scoped authorization (Partial).** Linux debug
`abd4640d4081705a76d4fc7ad9ed003ea0c7b8cae984082758a222cbfce28ad7`.
`scripts/rust-operator.py` checked conflicting and matching keys, an
ungated sibling, scoped launches, grants and Git uploads. A parent key
installed after Trial creation blocked execution. Removal did not replay
the denial; a fresh operation succeeded. Eight VM preflight, unit and
adapter cases passed. No physical signer or separate security principal.

**X1 · Signed pairing (Partial).** Linux debug
`3039ee0450281ab9b65247f44ab26bb766cccfa72db31190dd66db9d2ee7ef81`.
`scripts/rust-operator.py` substituted each peer pin during approval and
verified unchanged locks. Fresh signatures activated reciprocal status
channels. Acceptance succeeded once; replay failed. With a broken settings
key, Pause blocked a cached answer and unpause could not restore access.
Two disposable registries on one host, one synthetic operator signer,
distinct workspace keys, manual packets only.

**W4/X1 · Signing preflight (Partial).** Linux debug
`3039ee0450281ab9b65247f44ab26bb766cccfa72db31190dd66db9d2ee7ef81`.
`scripts/rust-operator.py` compared OpenSSL-derived fingerprints with
`plan` and Next open in a PTY. An invalid start key blocked a cold start
but not warm attachment. Invalid settings keys were distinguished from
disabled policy. Four CLI cases including synthetic MicroVM and FullVM
custody and the `rust-routes.py` console checks passed. No guest boot.

**X1 · Signed Git uploads (Partial).** Linux debug
`5f6c29014ec14ba911dcbba46c74229e0bd9abcc50b7f4215148d936e6748353`.
`scripts/rust-operator.py` published a reviewed ref and a changed tree
through a signed timer on a local smart HTTP fixture. Removing or rotating
the settings key paused subsequent uploads. Rotation during discovery
produced GET without POST for both upload paths. The paused save remained
inspectable and cancellation worked with an invalid key.
`scripts/rust-wip-publish.py` passed with SHA-1 and SHA-256. No external
repository, independent operator account or in-flight rollback claim.

**X1/W3 · Signed service grants (Partial).** Linux debug
`240674ee14b55525f85e43da90c23b2413533c4cc9a736827ff8a4d2bcc83736`.
`scripts/rust-operator.py` exercised model, Git fetch and package
confirmation and direct-grant refusal. Changing a synthetic account
endpoint mid-signature blocked publication; fresh approval succeeded.
Revocation still worked with an invalid operator key. Three broker
and five CLI regressions passed. No live provider or upstream request.

**X1/W6 · Signed transitions (Partial).** Linux debug
`fbe86c4d1c5ca141be1ae7071826a888ef5396c399084801d54b14b8efeb824d`.
`scripts/rust-operator.py` enabled exchange with a signature and
disabled it without one. A replaced shortcut invalidated a signed
remap. Draft → Live → Draft and Process → Container
→ Process passed with separate backups. A valid signature alone did
not satisfy startup review. Four related integration cases and the
operator regression checks passed. No guest-kernel transition tested.

**X1 · Signed preference adoption and recovery (Partial).** Linux debug
`75428e913f26e0599f524a635d346dbb77d2ccf63c0c845acbf36a0c7c761f81`.
`scripts/rust-operator.py` signed real refresh and recovery challenges.
A changed candidate, transfer hold, reused signature and new pending
exchange invalidated approval. Fresh recovery preserved the pending
exchange and original bytes. Four configuration regressions, two unit
and three adapter cases passed. Registry-owner key installation remains
outside the check; no separate administrative boundary.

**X1 · Optional cold-start signature (Partial).** Linux debug
`4e687d1cdc8785eeee3acf6cf8c3289702b23270d8de655ff517513316e7f2a5`.
`scripts/rust-operator.py` used separate disposable OpenSSL Ed25519 keys
and a real Process PTY. Cold launch, warm rejoin, Stop and signed exec
worked. Broken and changed public files, wrong key, replay, redirected
input, cancellation and partial Ctrl-D did not start work. Two unit
checks (including simulated expiry) and three adapter tests passed,
including denial replay. No hardware-presence, independent controller,
policy-change authorization, second machine or VM admission claim.

**D2/D4 · Lost last-writer Stop reply (Partial).** Linux x86-64 debug
`39b2252acb7ea88ab1c9907d300def86d8e0ad544f5d5b98719281bcd3bf8783`.
`scripts/rust-stop-race.py` interrupted the writer's real decision
response with GDB. The matching ticket recovered exactly one Stop point
or no new point under the no-save policy. Replacing only the ticket
resulted in a nonzero exit, not a second save. Missing and malformed
CLI receipts remained unconfirmed. Console Stop, entry/exit and eleven
terminal tests passed. No VM or cross-version recovery claim.

**D2/D4 · Last-writer result (Partial).** Linux debug
`fbb1fad79d736c6f3d1be32094a82b07f960486d51b853360adf8cd8b125197d`.
`rust-console.py --stop-review` verified terminal reset before the
result, no-save Stop and a saved point with a missing selected Pi
journal. The warning identified the correct point. Only the configured
shell override ran, not Pi or a model. Eleven terminal tests, managed
conversation round trip and `rust-entry-exit.py` passed.

**X2 · Staged exchange lookup (Partial).** Linux debug
`20ee6d808173a5c6fc7e1337a1f0fed789f78a6b17ff195d6d22383377643bb7`.
Four catalog tests, nine CLI integration cases and both private DefraDB
projection passes succeeded. Sender lookup returned sequence 2 at cursor
3 without exposing the recipient's Restore receipt. Wrong sender, wrong
exchange and missing projection were refused. The private result matched
local evidence after scoped rebuild. This is not a remote inbox check.

**W4 · Console countdown review (Partial).** Linux debug
`75809b3e4e4891fbe29091f4da8b30b7391dba2c19fdd769385a8a5da91afaaa`.
`rust-grace.py` exercised the action picker, cancellation, an intervening
CLI reset, stale approval and a successful fresh approval on a real
Process timer. `rust-palette.py` pointer replay checked disabled Keep
running and Plan at 90×13. `rust-console.py --stop-review` passed.
Time remaining is a sample, not a clock paused by the review.

**W4 · Keep running (Partial).** Linux debug
`ca163cc19304ce7a5b08df464df41692209b9a193e4d3d7a6e74ef46bf06139a`.
Four `runtime::empty` clock tests and `scripts/rust-grace.py` passed.
A single reset restarted idle and empty intervals. Duplicate, cross-Bay,
restart, active-work, suspended, expired and transfer-held requests failed.
Lost stdout left a fresh countdown. Restoring policy bytes after a refused
reset did not rearm the interrupted timer. Process scopes, not VM idle
detection. The ten-minute case uses a controlled clock.

**D4/D2 · Last-writer Stop (Partial).** Linux debug
`379387614ce75b584d66334717e887640a2da311957444818dc86f253c05d3d4`.
`rust-console.py --stop-review` held an exclusive history lock, changed
the retention queue during approval and admitted then disconnected a
viewer. Each stale or unavailable review kept the writer. Fresh approval
saved exactly one or zero Stop points according to policy. A failed FIFO
capture could be retried after repair. `rust-entry-exit.py`, terminal,
legacy approval and history lifecycle controls passed. Process PTYs only
for last-writer approval; no VM detach claim.

**D4 · Pasted detach key (Partial).** Linux debug
`833a2288ff336fe4745e3cfd8f51eeff485d7980a448481abf12413055e3971f`.
Eleven terminal tests, `rust-entry-exit.py` and `rust-console.py
--stop-review` passed in private PTYs. A bracketed Ctrl-] followed by
`y` reached Bash as data while the writer retained control and the
request stayed pending. Watch ignored the paste. Ordinary detach still
entered review. Unframed input is indistinguishable from typing.

**D0/D2 · Interrupted registration (Partial).** Linux debug
`29745a55569a7f7708e8bce3ade9a81b4018fe2c63bbda69029edac5876f8c08`.
Six Draft tests and `rust-settings-crash.py` workspace kit and published
fork cuts passed. Remove both UUID markers in a disposable two-Draft
registry. Kill Backfill at the first `fsync` with GDB: one marker remained,
the old plan failed, and a fresh review recorded only the other UUID.
A shared workspace lock allowed confirmation, an exclusive lock blocked
it without creating a marker. `/dev/full` after success reported completion.
These drills cover an intact registry, not loss of both identity copies.

**D0 · Registry bootstrap (Partial).** Linux debug
`ad3e041999119e35694bec0cc0f77e442e98742924b7be8d40d8e863ae3213ee`.
Four registry, three group-fork and 18 initialization caller tests passed,
including linked ancestors and `/dev/full`. Under a new temporary root
with three missing components, kill `bay init` at entry to its first
`fsync` with GDB. No owner existed. Five concurrent retries returned one
identity or busy. Holding the registry lock refused another attempt;
after release, `bay owner` and `bay init` agreed. Removed the fixture.
This checks process loss, not power loss before a parent directory sync.

**X1/X2 · Local sender evidence (Partial).** Linux debug
`a807dc8fcf3b591489df951cbe5ec06521eb3d8adb8f0aa368ecd5c8431c7963`.
`bay-cli --test draft -- peer_file_ observation_`, peer previews and
reservations, signed staging and Defra protocol controls passed. A sender
could record an outgoing ID after staging and again after private import
to Draft or Live. Wrong actor and unreleased offers failed. The native
scoped node replayed that field alone; group coverage then refused an
unrelated stale tail. No cross-device receipt or proof of recipient action.

**X2 · Single-workspace DefraDB replay (Partial).** Linux debug
`f7209afdff5fdaccb834e623259c54c0837192cb56324c71dc388084159c5ea3`.
Ten protocol tests, the scoped private node fixture and a separate
loopback-only CLI exercise passed. Replaying only one of two Drafts
left the other gap visible. Cross-scope confirmation failed even with
identical selections. After JSON and text output loss to `/dev/full`,
fresh previews and verified queries confirmed each submission. The
selection does not restrict the node-wide rights of the service principal.

**X2 · Checkpoint evidence lookup (Partial).** Linux debug
`85fe9535f2f3450b8fe70847ea31fb8cb5f2f8057450515bd4a2c19b2f968021`.
Four catalog and two CLI cases passed, covering distinct Beginnings,
changed pins, conflicting creation times and historical results after
local object damage. `private_defra_scoped_projection` rejected the
stale projection and matched local results after replay. This private
fixture tests operator observations, not access to checkpoint contents.

**X1 · Pin manual status decisions (Partial).** Linux debug
`afd825a58af586a1239e8387ce947013f9ea1175c74f28ca0bf08b3e135d33e2`.
Twenty-one device tests and two isolated CLI drills passed. Concurrent
requests refused crossed pins on Answer, Accept and Receipt. Lost
Answer and Accept output to `/dev/full` recovered the original answer
and receipt without consuming the other question. Manual acceptance
did not retain the signed packet. No two-host PINC run.

**X1 · Recover manual status questions (Partial).** Linux debug
`8c12889e62dee10c14a49dd65cadb4c593a9d99abeee7710183872fac993cb18`.
Twenty device tests passed, including expiry during list publication,
clock rollback, direct-channel refusal and unchanged quota. Two fresh
registries on one host recovered a request lost to `/dev/full`, reproduced
identical signed bytes, answered, accepted once and recovered the receipt.
The consumed question disappeared and could not resume. No remote dial.

**X1 · Local peer reservations (Partial).** Linux debug
`d562aa91c37ddeff91bc3042c6965718f8ed6bc1bfa082c8064a876a19407f86`.
Eight peer cases and two Live/Draft acceptance cases passed. Staged
notes counted toward the same encoded-byte limit after receipt,
rejection or no action. Sender cancellation freed the reservation, not
the rate charge. A full 32-slot endpoint admitted one replacement at
the original expiry, not one second earlier. Local journal only.

**W4d · Inspect registered terminals (Partial).** Linux debug
`af64c65f0d9db86e8303ff7fd57aad0fde91936f1b8b1ec1494e09c744537238`.
Private Herdr, tmux and Zellij PTYs retained focus on the original
terminal during inspection and refused closed registrations. Herdr
recovered the registered pane after `new` lost its reply to `/dev/full`.
Zellij refused synchronized input. A real BreakPane left another pane
in the old tab; Inspect reported only the historical tab and an
unverified location. No atomic focus guarantee or live operator session.

**D4 · Emergency shutdown with failed reporting (Partial).** Linux debug
`19d972724e96f945563c0058e449e98830a5b483e68ed8c9b2b9fdea755bc3c0`.
Four targeted CLI and adapter cases passed. `/dev/full` on either stream
did not prevent single or registry-wide withdrawal. A corrupt live Trial
stopped alongside an Exec; the other registry kept running. Missing
Trial metadata still failed the inactive sweep until restored. A dangling
Trials directory failed without sparing a valid Process grant. Not VM
shutdown, provider revocation or a persistent launch lock.

**R1 · Resumable copy replies (Partial).** Linux debug
`1e8ec1f188112d87984ca701e736b395cc006450394aee1717d8dabec8d6b9b3`.
Seven transfer and three CLI/adapter cases passed. Lost replies to
`/dev/full` at pause, cancel and publication identified the correct
Inspect command without printing private paths or the pin. Inspect
reported zero new bytes. A separate `O_PATH` sync failure retained the
published file and reported its transfer UUID. The framed adapter cases
covered reconnection and bounded advancement, not an injected sync failure
through a running pipe or an independent client host.

**R1 · Lost registry publication reply (Partial).** Linux debug
`ca9fb078cf863746334419f50608bc72ee18a5739f1512f64c275c034ea85e64`.
`published_group_survives`, `lost_group_fork_reply` and `whole_group_fork`
passed. Both source and destination directory sync failures left the
published fixture intact and reported uncertainty. Failed output to
`/dev/full` at confirmation, receipt and comparison preserved one mapping;
replayed confirmation refused. No real power cut or physical device move.

**R1 · Recovery directory identity (Partial).** Linux debug builds
`585bb82b9f74c75b0a7974ab1303b86c698ddf0d6e68430226fe33a991cdb679`
and `2269aee00086da015a333e258952cb24416a6ab0b061c20acd9272d95d8fc292`.
Targeted transfer, CLI, journal restart, group, kit and cold Git checks
passed. Swapped the parent, staging tree, scratch for both fork layouts
and whole-group scratch before extraction. Refused publication without
removing replacement contents. A substituted link did not change an
outside directory's permissions. Host writers must still quiesce. A
renamed private staging tree can need operator cleanup.

**W2/R1 · Signed settings publication (Partial).** Linux debug
`14eeec7074947e1f9d4e68e98456464a35f86a4504caef1a83387b9056b36335`.
Twelve settings/storage and four CLI cases (two native age) passed.
With the signing key removed, swapping a second authentic kit or replacing
the output parent invalidated approval. A `/dev/full` reply left the kit
verifiable under its original signer and new key. Removed the original
key and kit; restored offline in a fresh local registry. No independent
machine or power-loss result.

**R1 · Key and archive destination identity (Partial).** Linux debug
`582c950e726f6b22823969c582ac1ad0cd7550a1e1383cf0d89052f4303d670a`.
Twenty-four transfer and six CLI cases plus four local cold Git drills
passed. Redirecting an alias, opening private directory permissions or
replacing a parent blocked publication. Cancellation and rejection left
replacement files untouched. Forced a real directory sync failure with
an `O_PATH` descriptor; Bay reported uncertain durability and retained
the published file. A late VM handoff collision did not call retirement.
Quiescent host contract; not protection against concurrent hostile host
writes, power loss or proof of cross-device handoff.

**R1 · Whole-group source comparison (Partial).** Linux debug
`aa8e03e96334ee16705dff438c88259a618d02ea216164f69be3496f65cc9534`.
Nine group backup, rekey and fork tests and the published-byte regression
passed. With two stopped Drafts, `group compare` rejected a busy member,
wrong pin and same-size edits with restored mtime in either an ignored
project file or private home. Recovered a lost group receipt after
`/dev/full`; changing then reverting membership invalidated the comparison.
No external device or concurrent host editing guarantee.

**R1 · Current files versus full export (Partial).** Linux debug
`eabf1793d8f8cc4a846cb6b0d3add13bbba3a04b66fe9fc7088d1fc9fd2fd492`.
Six targeted Draft/Live and group tests plus all four local
`scripts/rust-cold-git.py` paths passed. Compared stopped files without
changing the last receipt. Refused a busy Live root, interrupted custody,
wrong key or digest, damaged or group archive, stale base, changed
history, unsaved home file, ignored edit and same-size project edit with
restored mtime. Lost stdout reported failure. No guarantee against
concurrent outside writes or evidence of independent hardware.

**R1 · Published rotation receipts (Partial).** Linux debug
`292b0c0708a2ccca28625a7f922fb9793b21230bf51620a3a17a6e62f21ce848`.
Thirteen transfer cases and the group rekey case passed, including
same-size replacement with restored mtime. In a delegated scope,
`python3 -IBu scripts/rust-cold-git.py` rotated both full and recombined
Live and Draft archives after removal of the source registry. Each
receipt matched independent verification. Recovered a lost `/dev/full`
reply, removed the old archive and key, then recovered the Git index,
working files, private settings, history and tools in an offline Draft.
Same host, not independent storage or hardware.

**W4e · Duplicate display names (Partial).** Linux Iced debug
`f2df068fd3b080aeed178eee0074d225ec2918eeb23a7ced49836837a2762a5b`.
Under private Xvfb, send two rows with the same name and first UUID
group but different modes to `bay-inspector-iced --watch`. Select
Live, filter by suffix, reverse the rows, rename the other, restore
the duplicate and remove the selected UUID. Observed the intended
selection, full grouped ID and mode after refresh, then the missing
selection notice. Visual check at 1080×740, not a screen reader test.

**W4e · Git attention (Partial).** Linux debug
`7359b8d13340b63d472ffc8fbbbf9024df53131dd5a689e31f5df5d3b7b0a8a6`.
Pipe `desktop snapshot --git` from a disposable stopped Draft containing
one untracked file in a new repository to each Linux prototype. Both
Iced and WebKit displayed **Needs attention** under isolated Xvfb (OCR).
The document portal lacked FUSE; no file actions were tested. Five
collector and CLI cases covered clean tracking, missing upstream,
dirty, ahead, behind, inaccessible status, settings and redaction.
Watch still skips Git. No remote fetch or non-Linux claim.

**W2 · Repair copy provenance (Partial).** Linux debug
`0b5e2c6b547c53d5c3fa54f58a560297a45f3b9050c19672e4979ad2f706736a`.
Two `bay-profiles` repair cases and four CLI Draft cases passed.
`profile status --recovery NUMBER` kept the original profile after
refresh, withheld file contents, and rejected altered bytes, damaged
records and an index swapped between equal-content workspaces. An
unindexed copy returned unknown provenance. Export/import excluded
the copy and index. This checks accidental mismatch, not hostile edits
by the registry owner or the outcome of an interrupted install.

**D3/D4 · Missing terminal program (Partial).** Linux debug
`c06fecfd17493ff163762cbe031f091b962bdffdbc521f3f28295306bce2085b`.
Under a delegated scope, `scripts/rust-entry-exit.py --bay target/debug/bay
--runsc .build/provider/runsc` checked Process and Container refusals
without a successor shell or completed receipt, plus successful gVisor
launch. Sandbox PTYs rejected missing executables on Process and gVisor;
Process also rejected directories and non-executable files. The adapter
distinguished setup refusal from real exits 126 and 127. This verifies
executable lookup, not availability of every interpreter or shared library.

**X4 · Placement decision writer (Partial).** Linux lab debug
`79803436d7910266fa17b59c6e1028a75dbb13b44c6a236e4fa0d9f086bc7135`.
In `tools/placement`, `cargo test --locked --offline --features vm-lab`
passed 14 cases, including every truncated prefix, an oversized frame,
different job, duplicate decision and pipe close before acknowledgment.
Clippy and Dylint passed. Local helper tests only. Repeat the guarded
pair before relying on this build; independent devices remain unqualified.

**X1 · Peer pause verification (Partial).** Linux debug
`1879a73abc0e2a04706a83aeeec5b29eaf3c0fef2bf12a7e8e3b590a198dd164`.
67 peer cases including the PINC/Vera pair, two host file acceptance
cases and CLI pause drills passed. Verification distinguished an absent
journal from retirement, rejected damaged markers and remaining custody,
and left unrelated offers and abandoned staging files alone. Checked
lost Pause and Unpause replies with `/dev/full`. This is a local journal
check, not confirmation of another device's state.

**R1 · Settings recovery key rotation (Partial).** Linux debug
`913042823fa4ce3487f0d49fe5e1a420a3030360bfc67c9a499da47ade988e4b`.
Eight transfer, two Draft and two native age kit cases passed.
A separate clean-registry drill refused a different kit from the same
signer and a replaced output parent after preview. A `/dev/full` reply
reported publication. After removing the disposable signing key,
original kit and old key, the rotated copy restored an offline Draft
with the trusted inventory pin. Same machine, not independent hardware.

**R1 · Publication after errors (Partial).** Linux debug
`47188789b81191f35503912b14a8a33687d07666fcab1e140f60b0558b926c72`.
18 focused cases plus interactive Import and Trial promotion drills.
A read-only registration directory at the last Import confirmation
left the recovered Draft present and unregistered. The console restored
terminal settings, exited nonzero and printed the correct UUID and
backfill guidance. Also exercised directory sync failure, collision,
enrollment output to `/dev/full` and Trial marker repair with the
original approval. Not a power-loss test or a legacy guest retest.

**W5 · Paired extraction (Partial).** Linux debug
`f5f54a72217ded789cf812d3732c7d6fb713501cfd21c18b0023ed6644f8dfd3`.
`history_extract` and `narrow_recovery` passed with 15 focused CLI,
lifecycle and group cases. `--paired` and History → Extract both
published the saved divergent files under one new directory. Matched
files remained independently writable. An unpublished staging guard
removed a nonempty read-only directory after the parent moved without
deleting the replacement. No claim of simultaneous in-place Restore.

**W4/W5 · Extract elsewhere (Partial).** Linux debug
`ef69458dbf00b6c022d7d178b66593fa6ae53eabef61bf4ae0a3bddeb63671ba`.
In disposable registries, `scripts/rust-palette.py` routines
`history_extract` and `narrow_recovery` passed. Recovered distinct
Draft and host files without changing either working tree. Cancellation,
parent replacement, occupied output, inconsistent Live marker, expired
point, reused Beginning, missing side, focus loss and queued confirmation
produced no extraction. Tested at 100×18 and 60×12. Eight Draft tests and
a directory sync refusal after publication passed. Keep the extraction
parent stable; not a power-loss or hostile-host test.

**W4 · Host confirmation (Partial).** Linux debug
`e5e58d9e77c1f8138599d4c02db08bcf250c6a3e82a77aad8dd0ce40e88741bb`.
Ten terminal cases and `scripts/rust-console.py --bay target/debug/bay
--stop-review` passed. A reported paste or focus loss declined a
handoff before dismissal. A separate 110×27 PTY with `on_detach =
"stop"` retained the writer after both events, Alt-y and Escape. Focus
gain followed by plain y stopped and saved once. PTY input simulation,
not proof every terminal reports paste or focus.

**X1 · Local-only exchanges (Partial).** Linux debug
`024f7cef2b43a98011e9ebb5d4a9de449b3d33067b733c60484cd5071c736025`.
64 peer unit cases plus the optional real Vera/PINC pair and eight
Draft integration cases (`peer_file`, `mode_switch`, `trash_`) passed.
Refused device status and bridges at either endpoint while allowing
reciprocal local review. The restriction survived pause clearing, trash
restore, switching both ways between Live and Draft, and a separate
Process → Container migration followed by rename. A retained disabled
row blocked migration. Not a machine-wide network restriction.

**R1 · Recovered group vs encrypted kit (Partial).** Linux debug
`7eb5893b1831d3a48112a45a68ddfbbbcacfc0e9dc213053791723a73f803732`.
Four group integration cases, two transfer inventory cases, Clippy and
Dylint passed. With the original registry moved aside, compared two
restored members, including links, inherited history and files crossing
a frame boundary. Kept a match across workspace rename. Refused a
different valid encryption, truncation, wrong key, an extra excluded
home file and equal-length edits with restored modification times in
either project or home. One filesystem, not independent recovery proof.

**W4 · Watch and handoff (Partial).** `rust-entry-exit.py` and nine
terminal tests passed on Linux debug `f85f85b7`: the viewer got a
read-only title and visible output without the controller's OSC
clipboard operation. Fragmented and interrupted strings preserved
visible text and cursor control. `rust-console.py --stop-review` on
`77e1579d` withdrew a visible handoff question after requester loss
and failed Stop. A late approval neither ran the synthetic `y` function
nor granted the replacement. A fresh approval transferred the lease.
A separate PTY held the request through the real 30-second timeout;
the review withdrew without a keypress and the same writer continued
after Esc. Clippy and Dylint passed on both builds. These are local
PTY checks, not a guarantee that every terminal displays the title.

**X1/X2 · Direct status withdrawal (Partial).** Linux debug
`e28f3e886a67e94e8d6cd73f25cbf5ed0984f4f6d9ac1344c976f8813937280c`.
16 device cases, the peer queue PTY, Clippy and Dylint passed. Two
disposable registries using real pinned PINC and Vera helpers over
loopback matched a delivered nonce to the `unknown` receipt. Separately
paused an already bound listener and a waiting poll. Both returned
a pause refusal without a payload, released the port within the three
second test deadline and refused a fresh exchange. Expiry observed
during handoff stayed refused after clock rollback.

The `--accounts --pinc` Q35 run stopped at the unchanged host pressure
guard before the direct-status phase (full memory PSI 1.12%, 11,481 MiB
available, zero scope OOM kills). This is **not** two-guest pause proof.
No model, fleet or independent-machine qualification.

**X1 · Local peer pause (Partial).** Linux debug
`7b3122fb0bfceb09609cf734af3a634c859bcae890152d5f6c1b3f56bd46e1aa`.
61 peer cases plus the separate real PINC/Vera bridge test, both Live
and Draft file imports and the peer queue PTY passed. A synthetic CLI
pair checked that pausing one endpoint leaves the other unpaused;
identity and premature unpause refused, clearing after approved channel
removal succeeded. Covered prior-generation rollback before first use,
both sides of private and staged offers, pending device questions,
receipts, damaged marker, busy workspace and interrupted journal cleanup.
No claim of remote recall, operator authentication or stopping an
already dispatched packet.

**W4 · Shared charge and cap (Partial).** Linux debug
`9593430d98dbdd6e25c2e172b6c8cc87b9adde6ade2fce552fa02ac15d72dd63`.
`rust-resources.py` in ordinary delegation and with `--require-memory`
under `bay-delegate --memory-max 2G --` passed CLI, plain and frozen
Resources PTYs, batch observation, disconnect, Stop priority and restart.
Missing, wrong-epoch and same-epoch wrong-path records showed unavailable.
Pairs of simultaneous supervisors in a 1 GiB and an uncapped scope
reported distinct run epochs, a common pool ID per pair and different
pool IDs across scopes. All four stopped. Observations are sequential,
not an atomic accounting total. No quota enforcement or load claim.

**W4 · Shared memory ceiling (Partial).** Linux debug
`4453adf6e45d18c5024c5964e076edb18e849c3637df76ef7919e8846b60ce7c`.
Two simultaneous offline Process supervisors in each `scripts/bay-delegate`
scope: default, `--memory-max 1G --` and `--memory-max 768M --` gave
`max`, `1073741824` and `805306368` respectively on the common parent.
Both workspace leaves, `bay-work` and `bay-control` read `max` in each
case. All six Stops returned points. Malformed options refused. A
disposable launcher requesting a different systemd limit than it checked
refused before starting the command. `rust-resources.py --require-memory`
under a shared 2 GiB limit observed charge and release during a real PTY
run. Not an OOM, swap, capacity or independent-client pooling test.

**D4 · Detached writer across account activity (Partial).** Same Linux
debug `abc995907d5f3cb7a0786a39370eece967e8f6588ee866c2dbf5e43de6d39027`.
Extended `rust-pair.py --accounts` with real `bay open` serial clients.
On both guests Ctrl-] returned the terminal to its previous settings
and left the primary waiting with no writer. The separate UID ran
its own checkpoint controls. Reattach delivered one line to the waiting
Bash: the launch token matched a copy held outside the sandbox, unlike
a fresh shell after Stop. Both guests verified the resumed edit, manual
point, operator Stop and home change and powered down. This tests a
scripted shell, not OMP, an independent physical host or desktop login.

**D0/D4 · Active operator scope (Partial).** Linux debug
`abc995907d5f3cb7a0786a39370eece967e8f6588ee866c2dbf5e43de6d39027`.
`rust-pair.py --accounts` initially exposed a profile launch failure
below an administrator-owned `0711` parent. After the traversal fix,
both Q35 guests ran offline Process commands before Start and after Stop.
During the running supervisor, the other UID had no access to the socket
path or write permission on the delegated `cgroup.procs`. The owner
rechecked the same scope, stopped, matched the returned ID to the latest
operator Stop, verified that point, the earlier manual save and the full
history, then read both edits inside the next confined command. The
original and canary were unchanged. Repeated with `--pinc`: five direct
polls and both refusal controls passed; guests shut down. No active
agent terminal or same-UID separation claim. 20 profile and ten focused
Draft tests passed, including search-only traversal and link refusal.

**D0/D4 · Separate registry owners (Partial).** Linux debug
`41532467824ece3d6809005b11cf5372fbb9b6fb77f7847a7b40ce36df02ba9c`.
[Two Q35 guests](reference/rust.md#two-guest-network-drill) with
`--accounts` on one host. Both guests passed PINC projection, then
two different unprivileged UIDs in each guest enrolled the same name
in separate registries. The 128 MiB volume triggered the low-space
refusal; explicit saves passed individual and full-history verification.
The second UID lacked read/write access to the first UID’s home canary,
original, Draft and index; Bay refused the foreign registry with status
1 and the expected ownership error. Original, private edit, canary and
manual point rechecked. Both guests shut down. No host accounts changed.
This does not qualify a shared desktop, same-UID agents or authentication.

**W4b · Read-only panel search (Partial).** Linux debug
`41532467824ece3d6809005b11cf5372fbb9b6fb77f7847a7b40ce36df02ba9c`.
`rust-console.py` and `rust-palette.py` History pages and mixed History:
search spanned a wrapped phrase, moved forward and back, kept the final
match visible after 60×35 → 60×12, and rejected paste. Typing `J` in a
Next open query did not inspect the journal; an explicit `J` still did.
This covers text panels, not interactive approval pages.

**W4b · History action picker (Partial).** Linux debug
`aa4f6936818f0fcbdc5cbfecbc56c4aa08c78875360824d14dbe6624617807af`.
`rust-console.py` and `rust-palette.py` History pages, independent
paths and narrow recovery passed. At 60×12 hover preview, click focus,
paste cancellation and a pinned filter left history intact. Live hid
Apply and disclosed host replacement; a seeded Draft without exchange
hid Reset. Paired Beginning offered pair comparison but no parent.
This covers History and the main picker, not all settings screens.

**W4b · Busy checkpoint lists (Partial).** Linux debug
`c1a911580e2f3bb2551594e184b749e0e6817a7de89e9c8416c78e67a3108632`.
`rust-palette.py` focused PTYs: plain and dumb terminals declined
inspection under a writer. Full-screen open and refresh returned to the
dashboard on contention or a dangling Restore stage; the marker and
retained list stayed unchanged. Reopening, filtered search, budget,
reset and mixed-session controls passed. `rust-grace.py` verified a
failed Stop left its capture marker through the reviewed budget
increase; the next successful checkpoint cleared it. This checks
index display and retry, not recovery of unsaved buffers.

**X2 · Filtered observation history (Partial).** Linux debug
`3b2c9b27d1d112d23e3611eb61088588d2f7faf09f65b651e894c22cb6203a37`.
27 catalog tests, nine Draft/group cases and the opt-in private DefraDB
scoped projection passed. All seven sample selectors worked on both
the first node and clean rebuild. A policy-only query refused a missing
projection document even though the omitted event had no policy.
Changing or dropping a sample selector invalidated continuation. The
native fixture waits for the Unix bridge listener before querying.
This is an operator projection, not cross-device replication.

**W3/W7 · Count-only dependency reader (Partial).** Linux debug
`fbbb8a121d339ee8420359db44fabe7ba302b00ee345505db04bfe38cf4c295c`.
Two client and six adapter checks plus `rust-restricted.py` passed.
With two required routes and three saved grants, the reader counted one
eligible and one wrong operation without disclosing names. Revocation
showed two missing. Busy and interrupted states returned no sample.
Mismatched owner, generation and target refused, as did unrelated requests
and the general adapter. No live broker or provider qualification.

**R1/W3 · Export a single selection (Partial).** Linux debug
`0132a8b35dede74448f8af450cccb69c8f85ee289b9a44e3b0eaba92476ab6c6`.
Both native age kit tests and five associated CLI cases passed.
Substituting another retained point referencing the same ciphertext
invalidated confirmation without producing an archive. A fresh review
of the portable point after a local-only save exported one member;
selective verification succeeded and full-history verification refused.
Only the sealed input selection is historical, not settings or files.

**R1/W3 · Selected kit coverage (Partial).** Linux debug
`98d8ae1509f218fb7562eca0dede18638bddc1c135fde53540e7ae88ff00747f`.
Two native age kit tests and five related CLI tests passed. One signed
kit matched a retained checkpoint locally and in an offline fork even
after a later local-only reference made full coverage fail. An expired
save of the same revision refused. Also rejected an empty Beginning,
swapped revision labels, busy history and an unresolved restore stage.
The selected digest identifies one manifest, not the full timeline.

**D2/BAY-20 · Inspect before importing (Partial).** Linux debug
`786c338df0d3553685b5bf47ce13df7e41e38215b703a2751c971744889f116c`.
13 session and 14 CLI tests plus the mixed History PTY passed.
Using synthetic Pi history, compare an encrypted checkpoint with its
fork's inherited journal, then rotate the source key. Only the matching
generation worked. Wrong adapter, archive key and dangling restore
stage refused. Explicit keys required the Live original lock; managed
inspection survived loss of both original and current journal. No
selection changed. This verifies saved metadata, not model completion.

**D3/W3 · Explain required routes (Partial).** Linux debug
`a4426cd4467c76a00c9fba1cc7f73196d1b8b32678074b6c5795b19db5444c7e`.
`rust-restricted.py` and both `rust-routes.py` modes passed, as did
three group checks. The stopped report distinguished missing, expired,
wrong-operation, withheld and eligible dependencies. Withdrawing a
synthetic credential changed both the report and the Service routes
panel. No unrelated grant, credential path or URL appeared in the report.
Malformed policy and running-state requests failed with empty stdout.
A restored offline kit had no dependencies. No subscription tested.

**W4b · Search retained points (Partial).** Linux debug
`b38c5a031bc660af512d35ff78053e9a88c1ca9bcc5373411e8fd0568eecce6d`.
The `rust-palette.py` `history_pages` drill passed on a monochrome
60×12 PTY: find a mixed-case label, wrap in both directions, find
`origin`, cancel and search outside a filter. The point list was
unchanged on exit. `rust-console.py` passed including help at 60×13.
This checks keyboard selection, not screen-reader navigation.

**D2/W5 · Interrupted save versus inherited data (Partial).** Linux debug
`47ac6f847aaa917aa1998c8330428ebf7ffd10b8346818b0609b3d6ee7a42469`.
28 focused tests passed. Kill Stop at staged, renamed and published
index barriers: in each case local extraction recovered the committed
generation before cleanup. In contrast, listing a fork's inherited history,
reading its receipts and extracting refused busy, pending or dangling
recovery state, leaving the destination empty. In a PTY, History **A**
and **V** refused a held writer and succeeded after release without
restarting the console. This does not simulate a physical power loss.

**W5/R1 · Review before extracting (Partial).** Linux debug
`75c72819121f909ad34ae7664e38e3994ee1e9e688339ea54f38242ca7c5dd1b`.
Nine Draft and two history cases passed. After removing the original
registry and checkout from view, preview both halves of an inherited
pair and compare them without extracting. Busy history, interrupted
capture, dangling restore stage and damaged host data all refused
without stdout. A Live fork distinguished both Beginnings. A History
PTY displayed both changed sealed references, not their contents.
No cross-machine qualification implied.

**R1/W3 · Offline fork input coverage (Partial).** Linux debug
`887e97f6ad4b08af476ea69e532fe1e4484fa1b52e4624d140f6c813dd3cd1e5`.
With native `age` and `age-keygen`, both configuration/history kit tests
and three Draft kit/fork tests passed. Withhold the entire source registry,
fork an archive, then check two inherited revisions against the signed kit.
A valid kit for the fork itself, swapped labels and a busy ancestor history
all refused without output. Releasing the lock restored verification.
No ciphertext was installed. This does not prove identity recovery.

**X2 · Signed observation timeline (Partial).** Linux debug
`2d3db9eb2af6dd64927c8c1f9cd5c06bf4434eea7e007bd2f5b13e91a1f0620f`.
24 catalog cases, 13 Draft/group cases and `private_defra_scoped_projection`
passed. Paging covered interleaved UUIDs, a changed limit, a replaced
journal, a corrupt suffix, stale projection beyond the first page and
replay into a second private DefraDB store. Text prints the continuation
after the events. Evidence covers the local operator audience only.

**X4 · Decision reader restart (Partial).** Linux placement v2 debug
`72e867b4e3e7ef6bbec379f4ccfd26cf553bd793879522989cf31436c724154f`.
Twelve tests, Clippy, Dylint and `rust-pair.py --placement` passed.
The restarted verifier recovered the 3/4 result from disk with only
a job pin after writer loss. Wrong job, earlier epoch, conflicting
outcome and malformed records failed locally. Both guests checked the
old protocol against admission and stopped. The v1 rejection was a
policy check, not a mixed-binary run. No supervisor restart claim.

**X4 · Lost retirement and revocation acknowledgments (Partial).**
Linux placement lab `f1753c6785e7685fbe2407081d8e5466ac5f2a6a82fc82a54974b1bc6c7ab105`.
Twelve local tests, Clippy, Dylint and guarded `rust-pair.py --placement`
passed. The two Q35 guests verified one PINC projection, two executions,
two cache hits, two reservations, two heartbeats and two read-only
reconciliations after slot-process SIGKILL. Only the second epoch's 3/4
grade counted. Revocation survived restart and blocked cached reads,
retirement and execution. Both guests stopped. Controllers survived;
neither host reboot nor physical separation was exercised.

**W7 · Restricted group reader (Partial).** Linux debug
`8527871cd227f2183ccf5fb7707b54ad5446445f36e07f1560208c4aa5d1daee`.
Seven adapter tests (`group_ open_pipe pinned_resources transfer_pipe
advancing_a_pinned`) passed. A private two-member selection allowed
four reports but refused execution, unexpected input and mismatched
requests. Contention cleared; a damaged third lock blocked writer review
without blocking inventory. Changing members even with the same revision
retired the reader. No workload or remote client receives this pipe.

**W7 · Export reminders (Partial).** Linux debug
`4595da9d87d24500fbcc43d061a114ccd771136db05be392e2de3163f4cc7cf0`.
Three execution group tests and five CLI adapter/group cases passed;
`group_graph` passed under umask 022 and 077. A verified receipt outlived
the removed archive, a new checkpoint cleared the match, stale generation
and unexpected input refused, and recovery markers survived inspection.
This measures receipt coverage only, not recoverability or ownership.

**W6 · Identify a moved rollback archive (Partial).** Linux debug
`de2d208e56f0b4782372230be5094abbb62903ca5602da5d33ca0734eadb51bb`.
Draft `mode_switch_preserves` and `transition_receipts` plus transfer
`rollback` passed: distinguished both sides of a Draft → Live → Draft
round trip, refused an unmatched or multiply pinned file, wrong key,
unfinished capture and legacy VM. Explicit generation verification still
worked during ambiguity. This checks trusted local receipts, not a
restore on another device.

**D2/W5 · Multiple key generations (Partial).** Linux debug
`3580595a0677567a780aba6acf688592d2b6a9ea1d155c02f80689f12997f22e`
verified all-explicit key assignments in an original history and fork
ancestry after retiring the Pi entry. The rotation fixture checked a
local default plus older external copies, a wrong per-point key, duplicate
and missing mappings, and an unused default. Eight focused Draft tests and
three parallel-reader tests passed. No independent-device claim.

**W3/W6 · Account rotation (Partial).** Debug Bay
`993458480e111d7f20f648b0458ccc06195a83a0c6702a7499522d4d50560433`
passed `scripts/rust-wip-publish.py` with SHA-1 and SHA-256 Git repositories.
A busy shelf, replacement schedule and failed tick that paused the same
policy each refused the previous batch. After account removal a fresh
review disabled the paused and ready selections, left the third active
and preserved local saves without another HTTP request. This does not
cancel external timers or reverse an upload whose response was lost.

**X2 · Approved settings and dense projection (Partial).** Debug Bay
`25e1dc8ae3c84681060e9378e1e39faefface8b6ea451db2b6f3be99dad8b457`
kept the previous generation and lock digest through an unapproved edit,
then sampled the new lock after refresh. A private native DefraDB test
replayed a page of 24 signed v9 records with every sample selected and
wide counters, followed by a plain record and another observed revision.
Two fresh stores returned the first and latest settings correctly within
the unchanged 2 KiB record and 64 KiB response limits. This is local
operator evidence, not replication or proof of policy enforcement.

**X2 · Restore observations (Partial).** Debug Bay
`d6433f12eb2ecda8fea721df363c28b296172e18c2f5ff02ace3fcbe4984ac25`
verified a Trial preimage after discard and paired Reset, while in-place
Undo refused the retired history. Damaged and missing preimages did not
advance the catalog. Selected restores omitted paths; peer and Trial
imports omitted source IDs. Private replay matched a combined signed v8
sample. This does not attest to the current checkout.

**X2 · Selected profile and checkpoint evidence (Partial).** Debug Bay
`632a4f4baacbf0d1138a17bbfa418931af000236e9494406b36d7aa4c1080a4c`
refused ambiguous profile digests, the wrong checkpoint history and a
damaged object. Historical inspection preserved the pre-pin state. Private
DefraDB replay matched the signed combined sample after store replacement.
No independent recovery or session decryption is implied.

**X2 · Observation history and retained anchors (Partial).** Debug Bay
`f20d9a9fa0282c1671d6f5386a3501596f7459ab34ac9394b421c134c7113e9c`
checked earlier positions after later observations, tied timestamps and
reversed clocks. A different registry and a damaged suffix both failed
anchor comparison. The private DefraDB drill refused an earlier anchor
with a later gap and matched first and latest heads on two successive
local stores. This does not establish an independent witness.

**X2 · Profile adoption samples (Partial).** Debug Bay
`3a211a85ed0e2ef48a4c662cc87fa96a5dd6d5a541a32b3c7567cfc38f219015`
distinguished fixed pins from current, changed and unavailable channel
heads. The private DefraDB drill counted missing profile samples and
compared a combined signed v5 observation against the host journal.
This is local operator evidence, not peer discovery or approval.

**X3 · Prepare and pin a direct poll (Partial).** Stripped build
`064186148d513d6971138b8ab11a1cc9442df939cced763160a585527fd3cba9`.
The two-guest rerun stopped at the unchanged host pressure guard
(memory full avg10 1.08); it did not qualify this revision. On isolated
loopback, separate disposable registries with real PINC and Vera
recovered normal and lost-output polls under the prepared request IDs.
Wrong and consumed IDs failed. A signed response for a different pending
question left both slots unanswered in the device test.

**X3 · Local PINC poll receipts (Partial).** Two disposable Linux
guests on one host, stripped Bay
`37d1c89af136b245fbc00ca05fa99a1bc2982660b18a21b722fc883b0bb56ff4`.
All five direct polls returned the expected statuses, including an
accepted dirty reply redirected to `/dev/full` and recovered by request
ID. Repeated local retrieval matched the receipt and did not increase
UDP sends. Unknown requests and revoked approvals returned no status.
This tests local delivery loss, not independent device recovery.

**X2 · Stopped Draft recovery observations (Partial).** Linux debug
`0c58ad2535d79899a42de7101cce117473e4615f7ff639f1f84cffd4f14fc918`.
Private DefraDB replay and reconstruction preserved a combined v4
sample. A full export tracked index changes after a save, while older
receipts lacked that comparison. Live and held workspaces refused
recovery sampling. This is neither backup verification nor evidence of
availability on another device.

**X2 · Approved barrier observations (Partial).** Linux debug
`a8758925f243abd95f36854a0341df862c44ac4854d4cfd6c9eb172114af36d4`.
Mixed v1/v2/v3 replay covered all five provider labels and refused
relabeling or stripping. Process Draft CLI checks covered both flag
orders, missing samples, custody holds and scoped group output. The
private DefraDB drill projected one combined Git and gVisor sample,
refused a changed gap set and reconstructed the journal in a new store.
Synthetic provider labels do not establish execution or isolation.

**X2 · Private replay preview (Partial).** Linux debug
`c0c57d53ba38f391267998a462a33715ac2c406ffd69e796dba637081c7617c5`.
Both isolated DefraDB stores stayed stale after query-only preview and
reported no gaps after replay. A Unix HTTP fixture required only queries
and counted one Git sample among two missing historical observations;
a duplicate failed. No write permission or future membership guarantee.

**X2 · Git review from observations (Partial).** Linux debug
`e4ed481cac410ad336255d764fb90dedc74684c13b33976fbb34f2a5f9b1a6af`.
Six catalog and two CLI checks passed, including clean, ahead, behind,
dirty, missing comparison, failed probe, non-repository and unsampled
states. `private_defra_scoped_projection` returned the same Git review
rows as local replay across two private stores. An edit without a new
observation did not change the result. No remote Git freshness claim.

**W3 · Broker journal interruptions (Partial).** Linux x86-64 debug
`1f3d09c42e8c0786f4739ca83273f3cc2bfba0b4bf2effaccc307edfd8caa441`.
`rust-settings-crash.py --broker` passed five cuts: displacement during
intent and completion syncs, disappearance between them, failed directory
sync on a nonempty journal and an equal-length edit at write return.
The two post-publication cuts left a saved grant; the other three did
not. Thirteen broker and CLI tests covered interleaved completions,
copied or edited intents, full logs, old readers and scoped withdrawal.
These are local observations, not independent provider receipts.

**X4 · Stalled child IPC (Partial).** Placement lab
`6d077fa9b41aa9c8e719be4422a8271c5ec10b763d48fed9dc1f3cfac27beacf`.
Ten tests passed, including a partial reply held open, a truncated reply
and a child ignoring EOF. Two disposable Q35 guests completed the PINC
projection and recovered one 3/4 decision across worker loss, expiry
and decision-writer loss. Both stopped. Stalls were injected in local
pipe tests, not in the pair. A timeout is not proof of non-execution.

**R1 · Verify after archive publication (Partial).** Linux x86-64 debug
`a55ea4809005c49e6eb79cd08b96ce00077c6d1891df2b4ef80f166cd7e1cc5c`.
21 transfer tests, three adapter tests and `rust-settings-crash.py
--transfer` passed. A collision during a staged inspection preserved
both files. Moving the journal at final sync withheld completion on
publication and replay; restoring it allowed verification. A same-length
byte change at rename return also withheld success. The source remained
intact. New publication reads the whole archive again after both syncs.
This is not evidence of physical power-loss durability.

**X4 · Pre-dispatch heartbeat (Partial).** Linux placement lab
`a0d129a532d6beb9250816679290fcf487547c1c72b319e27c3c6c0710add089`.
Nine tests, build, Clippy and Dylint passed. The guarded
[guest pair](../scripts/rust-pair.py) with `--placement` required two
reservations and two matching live heartbeats, two executions and two
cached replies. Both guest projection probes passed. After worker death,
network loss, expiry and decision-writer death the coordinator recovered
one accepted epoch-2 grade (3/4). Both guests stopped. Local tests
refused mismatched, late, restarted and revoked heartbeats. No continuous
liveness guarantee, physical-device handoff or production scheduling.

**D4/D5 · Standalone OMP edit through Undo (Partial).** Linux x86-64,
100×28 PTY, `pyte` and a **scripted** loopback provider. The actual OMP
client issued one write with a successful native tool receipt and a
completed answer persisted before detach and after Stop. After revocation,
the edited Python function passed three held-out inputs inside the Draft.
Independent inventories checked an untouched original, stale Apply refusal,
reviewed Apply and Undo, including the unrelated binary file. All retained
checkpoints verified. The lab retired. A wrong OMP pin was refused. No
inference, subscription, Herdr or independent-machine claim.

```sh
systemd-run --user --scope --quiet -p Delegate=yes -p MemoryMax=10G \
  -p MemorySwapMax=0 -p TasksMax=2048 \
  python3 -IB scripts/rust-pty-review.py --bay "$bay" --omp "$omp" \
  --bay-sha256 b89c5c16dad7acaf5f546e1fae40f00069e9a197e8960a14d08124fba45a130d \
  --omp-sha256 91383cac9bee60ff5c4c8434a4121766828c4b1e2639c5ef4e0a85637c6a725a
```

Use independently verified hashes for other builds. This is supplemental,
not a substitution for any of the six daily controls.

**BAY-20 · Visible text before withdrawal.** Both the ordinary run and
`--interrupt-reply` passed on those pins. The latter reopened the same
OMP conversation cold, waited for visible text in a new scripted reply,
then revoked the route before the final chunk. The provider disconnected.
Explicit inspection distinguished the prior normal `stop` from the
interrupted `error` or `aborted` in the current journal, encrypted Stop,
Restore preview and fresh import. The recovered bytes differed only by
the new header ID. The selected conversation stayed unchanged. The first
turn's file edit remained independently testable and reversible.

#### Candidate-bound supplemental costs

Use a quiet Linux machine with an isolated systemd scope. This checks
local repeatability, **not** distribution trust or D6. Review the hashes
against independently trusted artifacts before running the second command.
Do not accept a fresh review automatically after any change or refusal.

```sh
cost() {
  systemd-run --user --scope --quiet -p Delegate=yes -p MemoryMax=10G \
    -p MemorySwapMax=0 -p TasksMax=2048 \
    python3 -IB scripts/rust-cost-evidence.py --bay "$bay" "$@"
}
unset plan_id
cost --case batch --review
```

Stop on failure. Set `plan_id` only from the independently checked
report, then run separately:

```sh
cost --case batch --expect "${plan_id:?review first}"
```

Use `--case tools --mib 1` for executable sharing, or `--case repeated`
or `--case varied` with a trusted standalone `--sysroot` for interactive
edits. Repeat identical options on both calls. Batch without a sysroot
can omit incremental compilation. Compare only like fixtures. The review
binds the candidate, drivers, named executables, selected compiler inputs,
sample count and local scope settings. It does not pin the entire OS or
dynamic libraries. A completed run reports before/after admission readings
and checks for remaining processes. No report means no result. Inspect any
retained lab privately before cleanup. Never combine these measurements
with daily-control receipts.

**D2/W5 · Interrupted conversation key rotation (Partial).** Linux x86-64
debug `0e592b6ea4f2574f4d49264c4f737e38171fa928073853ea3a05ecd7326efb31`.
Both `managed_key_rotation` cases and all eight `rust-settings-crash.py
--rotation` cases passed. The new cuts killed the process immediately
after staging-file creation, failed the file sync, and failed the witness
directory sync on retry after an interrupted rename. No failed attempt
replaced the old key in these three cases. Fresh review recovered both
generations from separate backups after deleting the disposable registry.
Process and syscall faults on one machine, not physical power-loss proof.

Follow-up `b89c5c16dad7acaf5f546e1fae40f00069e9a197e8960a14d08124fba45a130d`:
three `managed_key` tests and nine rotation drills passed. `custody-sync`
removed the disposable key store twice. Ordinary recovery failed the
registry sync at creation and retry; rotation failed the key-store sync
at creation and retry. Neither advanced past the unsynced directory.
A fresh confirmation recovered the original point, then both generations
survived export, source deletion and independent offline import.

**D4 · Actual tmux status strip (Partial).** Linux debug
`9a8a1ad685341365d23b6ef07ff9662719eb62477b8d51dcd63afe0fb46dc925`,
tmux 3.8. Run `python3 -IB scripts/rust-tmux.py --bay target/debug/bay --tmux /absolute/path/to/tmux --strip`
with `pyte` installed. In two isolated clients the active window showed
`demo / Draft` at 122 columns and `direct / LIVE` at 72. All 14 sampled
status rows matched: approval, startup, halfway through 40 shell title
updates, idle, rejoin review, restored viewport and warm input. No private
title marker or `/work` path appeared in those rows. A shell variable
survived detach. The default drill also passed. This tests the stock tmux
layout with `NO_COLOR=1` in the launch environment, not continuous
visibility, custom status formats, or OMP's activity indicator.

**W3/R1 · Checkpoint inputs in settings kits (Partial).** Linux debug
`bbded73da14d25a6e8a32588000bdab5d6ca2126f7145d72b03c96b40afb52ea`.
Six native age tests and two configuration-kit cases passed. Three
checkpoint selections produced two distinct signed inventory members
and one completed export decision per revision. Removing one selected
record prevented publication without a partial kit or completed decision.
Empty, stale and local-only selections failed. The kit still excludes
checkpoint contents and private identities. No separate device tested.

**W3/W6 · Pending changes and Git disclosure (Partial).** Linux debug
`5d15774109998da90367ca3884dc0d0924e368312ba7f1a0cabd710db615128f`.
Seven broker cases and `scripts/rust-{routes,wip,wip-publish}.py` passed.
A live Draft under `rust-wip.py --cuts` refused settings, migration and
transfer holds introduced mid-capture without replacing its receipt or
adding a bundle. Loopback tests interrupted active model streams and
stopped Git publication after discovery, before sending the pack.
Revocation and cancellation stayed available. Quarantine required
cancellation; legacy recovery refused a replaced policy. No remote
provider, power loss or already-delivered byte recall was tested.

**BAY-12 · Binary transfer review (Partial).** Linux debug `0b05f891ff8b724acdcd198e93cc744edd491bb4df8ac3c01c6629397f70d89f`.
In a 140×40 terminal, `marked_exchange` reviewed a nine-byte binary deletion
in both directions, refused stale confirmation, committed the reviewed
batch and restored the exact bytes with Undo. Focused `bay-reconcile`
and `bay-peers` checks covered repeated bytes, insertions, disjoint
changes, missing sides and peer receipts. A replacement span is not a
byte-for-byte inspection. Recipient hex previews remain private.

**W6 · Offline Git recovery (Partial).** Linux debug `28760ba7286ff11aa0aa1a1713406969e23ed1d4f1d86da8004ea47cbecb15f3`.
`scripts/rust-wip.py --cuts` recovered archived save 1 after damage to
save 3 from SHA-1 Draft and SHA-256 Live into separate network-off Drafts.
Verified parent, tree, working bytes, executable bit, symlink, absent
remote, unchanged Beginning and source edits. Refused active sources,
transfer holds, stale approvals, nonempty destinations and correctly
checksummed bundles containing unrelated commits. `scripts/rust-clone.py
--interrupt` passed both formats including late withdrawal and controller
loss. Same registry only; not an independent backup or host-loss drill.

**X4 · Abrupt worker loss (Partial).** Linux lab `e49bcb9f86b2c90380588c4ce678b23cc4f0e7c887958a41278bf8f7140b57f8`. Eight placement tests, build, Clippy and Dylint passed. SIGKILL after reservation in both epochs left the slot unavailable for reissue until explicit retirement. A duplicated directory descriptor did not retain a released lock. The journal recovery paths sync before replying; no power loss or injection between rename and sync was tested.

**X4 · Worker reservation loss (Partial).** Linux lab `60c8de24679b47f8834dc5c8fc9e5d4a59c4c9187d42c1d7a328cddd4269a5c9`. Eight placement tests, build, Clippy and Dylint passed. Reopening a reserved slot in either epoch did not renew the start deadline. A delayed durable start left an interrupted job without a grade. These are local journal checks, not guest reboot or physical-device evidence.

**D2/W3 · Checkpoint input references (Partial).** Linux debug `1dd8281853f6a776526a7f70fbf4697e6283d3ae08f4d919c591fe174114fba1`. Native age fixtures verified missing-record reporting without blocking checkpoint verification. Paired capture showed both selected IDs in a 128×42 History terminal and rejected host-only selection. Chunked and whole-file histories accepted 32 references, refused 33, rejected a downgraded index and retained the version 7 fence through Reset. This covers explicit selection, not automatic input association or portable key custody.

**D3/W3 · Absolute account cutoff (Partial).** Linux debug `ca17fbfd46a9b94488779937065996ac69aaf09a0b690cc42f5fb5516a615e0e`. A disposable running Process lost route eligibility as time elapsed without a binding edit. A second preview could not be confirmed after expiry; withdrawal remained possible. A changed-tree WIP tick paused without a send reservation once the unchanged account could no longer cover 120 seconds. Broker tests checked equality and one nanosecond short; `rust-wip-publish.py` exercised both Git object formats against private loopback. No provider subscription or automatic renewal tested.

**W1/W4b · Choose a startup preset (Partial).** Linux debug `57df95aa5a49efef6d5697a348eff0bfb185e59ce2ae95c74c5d8d3ea09920bd`. `rust-entry-exit.py` exercised the Process picker with 32 entries, custom shell descriptions, pointer review, cancellation, queued confirmation, stale same-generation locks, competing Start, headless startup and one-shot replay refusal. `rust-palette.py` pointer navigation and entry lifecycle checks for Process, Container and gVisor passed. No VM preset activation.

**D5 · Group export history (Partial).** Linux debug `4d53b002d3d71f1c0ecf696d86c405fffa999df7b052e3032e591bc79de73870`. `groups` and `draft` tests distinguish old, absent, future and legacy receipts, rename versus checkpoint drift, busy, Live, missing and interrupted members. A matching receipt survives archive deletion and uncheckpointed edits: no claim of actual restore readiness.

**X2 · Private Git observations (Partial).** Linux debug `057877d7f738f382f3f9ce664a0c80b2448be6dc535234d8b27f7eb8b375e1a7`. Read a v1 event written by the frozen pilot, added a v2 Git sample and confirmed the older reader refused that journal. `private_defra_scoped_projection` verified counts across gap repair, re-provisioning and group coverage on isolated loopback. Draft tests checked withheld observations during recovery, local-only upstream counts, path/ref/URL omission and superseding a Git sample with a plain event. No hosted data, remote fetch, peer publication or multi-device qualification.

**R3 · Migrate to manual startup (Partial).** Linux debug `e972ed4e3b2277007327ddf02b9a9739f248406b758653a39ebcffa6d5e396fa`. `rust-restricted.py` migrated a custom Process entry to Container with `--entry none`, checked the command-free receipt and recovered the original argv from the encrypted archive. Crossed shell/manual plans and startup approvals failed. Guarded local microVM and Full VM drills switched from custom startup to manual, reattached after F6, then recovered terminal edits on Stop. No live memory transfer or second-machine qualification.

**W5 · Mixed conversation histories (Partial).** Linux debug `959a39f061329bddb21b9bf6e5b15982cce32d638dd2d2b04a759ed01828138a`. `draft` and `parallel_readers` cases verified synthetic Pi and OMP v3 journals together, distinct directories containing `=` and `:`, a shell migration, fork ancestry, multiple keys and contention. Wrong, duplicate, unused and missing assignments failed without a partial success report. No model execution, independent machine or external backup qualification.

**W6 · Earlier Git saves (Partial).** Linux debug `151b2dbc76844666e7adb84cb5a3d6e6a570ce6cb19094b753187bd1fcca73d3`. `scripts/rust-wip.py --cuts` verified an earlier save with a missing or corrupt latest receipt and damaged current bundle, refused a rolled-back baseline and wrong-slot or linked receipts, and resumed from an already retained receipt. Draft Git SHA-1 and Live Git SHA-256 passed. `scripts/rust-wip-publish.py` checked both formats against local smart HTTP, including no requests from inspection and independent pre-history publication guards. Not an independent backup, signed history or external server test.

**W3 · Run-local service routes (Partial).** Linux debug `6d6bb1459a48633d01cfe9af78e6374bcf8cfa76cf47870b7701e2edcd14dcea`. In a delegated scope `scripts/rust-routes.py --bay target/debug/bay --runtime` compared the CLI and real terminal with networking off, an empty listener, a rotated synthetic header, same-name reapproval, cold restart, malformed saved policy and stopped workspaces. An inotify access watch with a positive control saw no header reads during inspection. Broker tests rejected mid-scan replacement and distinguished observation from latching withdrawal. No external account, inference, successful delivery or guest listener qualified.

**W5 · Budget expiry accounting (Partial).** Linux debug
`52611ece0603dfe65c61685bc54333e6ef2b0784c12d2e9f3fbaea19db4561f2`.
A stopped budget reduction reported the observed difference between
two history allocation readings. A changed retiring object invalidated
review despite unchanged surviving charge and expiry IDs. Shared
ciphertext, protected content and Undo were retained. History at 60×12
showed the projected charge and observed change. Neither value establishes
filesystem-wide savings.

**R1 · Private startup inventory (Partial).** Linux debug
`57aa17b23b0400af3780cd4e9d240ca097b2d8a8d3f81c9f7d29ef032b428acc`.
Restored a kit after removing the source registry and signing key.
Only explicit inspection showed the approved entry and shortcut, not
a pending edit. The destination stayed stopped with a shell and no
presets. Signed duplicate and escaped-equivalent names, excessive entries,
kind mismatch and invalid working directory were refused. Offline microVM
and Q35 checks recovered the shell definition without enrolling or starting
a guest; missing images and changed Q35 launchers failed image verification.
This was same-host recovery, not independent hardware qualification.

**D4/W4 · Reviewed warm terminals (Partial).** Linux debug
`1864008b26ab0db6100f655663b3686230f787a346afff418263f2c4c147d3c5`.
The entry PTY drill rejected a same-generation lock change, idle-to-busy
transition, equal-count viewer replacement, replacement of the same preset,
command-to-Bash transition and Stop/restart. Watch saw output but could
not write the marker. Stale approvals added no Open or reattach points.
The Live join drill and console Stop review passed. Scope: host-managed
warm Open and Watch from the library, not guest consoles or external
terminal launchers.

**W4 · Named local entries (Partial).** Linux debug
`9a4cd6c11673d084954f66c6437e3607b73b0b2193ddc51ff54664173e1be384`.
`scripts/rust-entry-exit.py` ran two different commands in a kept
Process, rejected mismatched writers and same-command aliases, resumed
a successor Bash in `src/`, held status 21, reset only its claim and
retained an interrupted claim. A prior failed command could not create
an Open checkpoint or end a subsequent run. The PTY Plan view showed
the approved name and kind without arguments during a pending edit.
This does not qualify named guest entries or separate native agent
conversation pointers per preset.

**W4 · Per-open entry overrides (Partial).** Linux debug
`93b604dcf4e086a12efdf2cf364d0381b30f4089d02f997160440cf84ab70bb0`.
With two Drafts bound to the same directory, `--entry none` started
only the chosen default. `--entry shell` rejoined a manual Bash with
the same variable, refused an attached and a detached command, and
later rejoined its successor shell. The command ran once. Separate
guarded microVM and Q35 runs each started headlessly, entered a shell,
wrote a file and returned it on Stop without changing the lock. Q35
refused a second writer. A stopped legacy fixture rejected redirected
interactive launches without changing registration; this was not a
legacy guest boot.

**W4 · Cold-open commands (Partial).** Linux debug
`db7658cf63c14ff6a3b5f2f79f056d80c0af519a8eca6512c3b0a6eb5c6dc8c3`.
In `scripts/rust-entry-exit.py`, Start and a manual shell left the
command unused. First Open ran it; reconnect and a successor shell
didn't. Duplicate Open left the supervisor available without adding
a checkpoint. A second run launched once and Emergency Stop blocked
subsequent replay. A separate Process PTY changed `once` to `cold-open`
and back with the same arguments. The dashboard showed eligibility
without private arguments; the command ran twice total. Receipt tests
covered nonzero exits, signals, missing records, malformed claims and
explicit reset. Not a guarantee across independent registry copies.

**W4 · Read the result after Stop (Partial).** Linux debug
`53429e0ecfc850e1aa45463a6f6f5955f25ba23f667fcbb1dff97d5f3969d792`.
The entry-exit drill paused a Process writer while the command printed
12,000 columns and a closing marker. After Stop, the resumed writer
with queued input saw both the marker and status 19 before dismissal.
A withheld claim triggered the unsaved-receipt warning without opening
a shell. Separate PTYs checked the dashboard preview, instant success
and a terminated Bash command; the displayed supervisor status (143)
matched the stopped receipt. This is not a terminal recording.

**W4 · Shell after a successful attached entry (Partial).** Linux debug
`0aa056ba241dfa97b7be4f811f6c7a4c0bec35320f879c3ceb4f3efa0f99f713`.
`scripts/rust-entry-exit.py --bay target/debug/bay --runsc .build/provider/runsc`
exercised Process, Container and gVisor. Process included immediate
exit with late resize, competing clients, lease replacement, manual
shell, detach and reattach, missing executable, exit 23 and explicit
close. A checkpoint comparison against Beginning showed the command's
edit but not the subsequent shell edit. Separate Process drills covered
detached exit and a lost claim at receipt publication (neither spawned
a shell), plus `bay -i` preview without exposing arguments. In isolated
offline OMP and Pi terminals, Ctrl-D returned to sandboxed Bash, a
file written there survived exit and Stop, and Pi retained its selected
ID. No model turn, host configuration, live account or VM was involved.

**W4/R3 · Manual startup through Full VM (Partial).** Linux debug
`efd3eee119b523a16a1355592117fca7b23c3a96d7662e25d7f81ff3cfb46876`.
A guarded Process → Q35 → Process exercise rejected a nested manual
entry, preserved root `none`, and showed `[]` → `["/bin/sh"]` → `[]`.
The second PTY was refused with instructions for a single terminal.
After F6 the next client observed the same shell variable. The edit
survived Stop, signed settings verification and the return migration.
The downgrade required separate startup approval. Guard and cleanup
passed. `rust-restricted.py` checked both root and inherited nested
migration guidance. This does not qualify arbitrary Full VM agents
or transfer a running shell between providers.

**R1/R3 · Settings-kit recovery checks (Partial).** Linux debug
`af6aceb3bcb341880f2df9f94e3971f9e71c9ffc908a2d77c0d6ca02d3dc6f6d`.
`kit verify --check-image` reported no image required for Process.
Fresh registries refused missing and accepted matching Container, gVisor,
MicroVM and Full VM inventories. A changed OCI inventory and a missing
or different Q35 launcher failed. The MicroVM case used a signed test
manifest and a real retained archive, not a guest launch. Q35 migration
failed without the lab's private libraries, then succeeded with
`BAY_QEMU_LIB` and produced a kit that passed the destination check.
An image check is not a runtime readiness test.

`--bundle` rejected a substituted tool slot and modified executable.
`--records` detected an identical file mounted over a recovered inventory,
a changed policy, an extra record and a changed encrypted copy. The native
age test included a restored inventory over 1 MiB. A recovery fixture with
the registry and export on separate filesystems passed; a registry under
`/dev/shm` was refused by the sealed-input exclusion for `/dev`. No
independent computer or production credentials were used.

**X1 · Explicit Live peer changes (Partial).** Linux debug
`cf249f936325bd845058eaef401fba0337a8912540f1441d476a14a2132cd588`.
`scripts/rust-peer-crash.py --bay target/debug/bay` passed all 40
combinations: Draft or Live, add-only file or change-set create, replace
and delete, interrupted before swap, after swap, before acknowledgment,
on output failure and after Undo. Checked actual original bytes and mode,
unrelated edits, host warnings, receipts and absence of repeat writes.
A separate offline Container → Process Live run refused missing or pending
opt-in and reverse offers, preserved a divergent target, then replaced
and undid a matching file. Withdrawing the Live flag after preview
invalidated the offer even after restoring the exact preferences.
33 scoped Rust tests, Clippy and Dylint passed. This is a local host
operation on one `share/NAME` path. No network delivery, multi-file
atomicity or protection against arbitrary outside writers is implied.

**R1/R3 · Rollback receipt check (Partial).** Linux debug
`c17ce0fb2715273d33aaada9b87989810a7acb4434baebd100bce1be3bf3c06d`.
`bay migrate verify` passed with a relocated archive from Process →
Container even after rename. Refused a generation without a pin and
a truncated file. Seven transfer and CLI cases covered mode changes,
another valid backup under the same key, wrong key, unchanged pending
capture, prior export behavior and a UUID-named legacy VM archive
with matching digest. Clippy and Dylint passed. Requires trusted
receipts; authenticating the bytes does not exercise a restore.

**Same-host recovery rehearsal on that binary.** Seed an offline
Process Draft with `work=original`, change its private copy to `private`,
add a synthetic home note and save one manual point. Switch to Container
with the `rust-workspaces.py` image. Verify the transition and transfer
a copy of the encrypted pre-switch archive. Run destination commands
under `bwrap --unshare-all` with system tools, private `/proc`, `/dev`,
empty `/tmp`, the host executable, separate read-only key and new writable
destination only. Neither source registry, original nor OCI store was
mounted. Initialize and fork with the verified digest. Observed new owner
and UUID, Process Draft, network off, no exchange, empty grant list,
private file and note intact. Replaying confirmation failed. Verified
the new history, checked both ancestry points against the old UUID,
extracted `original` and `private` separately and checked the untouched
host file. Both temporary registries removed. Same host and operator,
not an independently administered recovery or D6 qualification.

**R2/W7 · Trial promotion custody (Partial).** Linux debug
`5944e971628ccb6758d1e76fd8a77d3a9b4e36831b503f094719a82b57c3ae10`.
In `rust-trials.py`, removed the Trial marker and withheld the published
Draft, leaving only its registration. Inspection still reported promotion.
Execution and promotion retry refused. A symlink could not replace the
destination. Returning the original allowed the same confirmation to
repair the marker. Trial adapter inventory, console and plain PTYs, CLI
Clippy and Dylint passed. Not recovery from losing all three records.

Repeated with a previously issued adapter target. A real offline Trial
command appended one byte and a download returned it. With only the
registration left, inspect, download, retry and a fresh operation all
refused without data. The same pipe returned the original receipt and
the witness remained exactly one byte.

**X4 · Placement journal recovery (Partial).** Linux lab binary
`9ec8953034a235746b05da42b33500d83064ef958652158e83e00accb9ecf881`.
From `tools/placement`, `cargo +nightly-2026-08-20 test --offline --locked
--features vm-lab` passed all six cases; build, Clippy and Dylint passed.
Tested the 512-byte boundary, unsafe files, invalid initial and exhausted
epochs, conflicting worker results, interrupted execution, revoke and
duplicate decisions. No guest reboot, external device or placement of
user work. No rollback protection against valid older local evidence.

**W3 · Account scope identity (Partial).** Linux debug
`3b8787d4023a2b59ed106b0939c461efdbd627d2552e0aecabe9bc2321dc9b41`.
Broker `account`, CLI Draft `account_grants`, Clippy and Dylint passed.
An intact policy and head copied from a different UUID yielded partial
inventory for matching and unrelated aliases. Correcting them restored
the complete report. With a synthetic model slot removed after approval,
renaming the same workspace changed its withdrawal plan but not the
inventory. Fresh approval withdrew the old generation's saved grant.
No provider call or provider-side revocation.

**W2/W5 · Private copies at purge (Partial).** Linux debug
`8edbbb90f7c0e5c78c6eed020f0d24540744e049ef4ddc4a6260e0b762b6bc0e`.
Draft and group filters `trash_ quarantin profile_repair` passed 13
cases, as did CLI Clippy and Dylint. A numbered recovery file appeared
in the count and loss warning, not as plaintext. Rename invalidated
purge approval. Unsafe permissions blocked purge and left the file
recoverable via Restore. This is not a backup or secure erasure.

**W2 · Preserved edit discovery (Partial).** Linux debug
`245caecbb59ced6ea1396423918f50364759a4f33ae1e6bdc7006a5ca7a03f9b`.
`profile status --recovery` found a prior private edit without printing
contents. One profiles repair test and three CLI Draft cases passed,
including missing storage, symlinks, hard links and export exclusion.
With disposable files `9` and `11` at mode `000`, the CLI counted both,
reported the sparse file's logical length and selected `11`. Refused
noncanonical names, FIFO, unsafe permissions and a synthetic Bubblewrap
bind alias at `profile-recovery` (EXDEV). The original empty directory
remained empty. Clippy and Dylint passed. Metadata inventory neither
authenticates these plaintext copies nor reconstructs their destinations.

**W4b/X1 · Private review commands (Partial).** Linux debug
`81934be8df403c685c41eb8b94cb2eff2ff15fd6e8d204812bdbb57b95387187`.
`rust-palette.py` peer queue PTY checked exact sender, recipient and
exchange argument order at 90×20; resized to 40×35 and required a
fresh, wrapped frame for change reviews. Unreleased incoming offers,
payloads and plan IDs stayed hidden. Release preview returned the same
plan. CLI Clippy and Dylint passed. Host review remains separate; no
clipboard integration or approval inside the pager.

**X1 · Recipient text review (Partial).** Linux debug
`5efb191420c42543efa25fb43436799d9e82f7269d8e14cef6e7ed2df0adccc2`.
Four `bay-reconcile` transfer diff tests, five `bay-peers` change
tests, the peer queue PTY, Clippy and Dylint passed. Reviewed creation,
empty replacement and empty deletion. Checked terminal control escaping,
binary omission, and absence of review text in both exchange records
and the accepting response. The preview is private to the reviewing
terminal; it is not redacted against capture by that terminal.

**X1 · Single-file changes (Partial).** Linux debug
`2e48040346f7179808e9a39d1109b3d18772752f4c0d8269259756d5fdeba02e`.
With the synthetic `rust-workspaces.py` OCI image and a stopped offline
Process Draft, put `old` in `share/report` on both sides. Approve the
[one-way channel](reference/rust.md#review-a-change-between-two-saved-drafts).
Save twice on the Container side with `printf revised >share/report`
through `bay exec` between saves. Reverse offer refused. Reviewed both
hex values, accepted replacement, confirmed Undo, read `old` through
the Process shell and `revised` in the sender.

- 38 peer cases, the separate real Vera/PINC note case, five history
  restore cases, five lifecycle cases and two CLI peer cases passed.
  Repeated consent and root checks were exercised with `inotify_init1`
  returning ENOSYS. Unauthorized verbs failed before the missing Vera
  helper. Tested wrong bases, sibling edits, aliases, links, expiry and
  revocation, empty replacement versus deletion, exact byte limits and
  dropped decision after Undo for each operation.
- Queue and channel PTYs, `rust-trials.py`, Clippy and Dylint passed.
  `python3 -IBu scripts/rust-peer-crash.py --bay target/debug/bay`
  passed all 25 cases, covering Live/Draft file additions and Draft
  change creation, replacement and deletion. Interrupted before and
  after swap, before acknowledgment, and lost output after commit or
  Undo. Recovered original bytes and mode `0640` on both destructive
  paths. Acknowledgment after Undo did not reapply the change.
  Requires stopped, fenced trees. No atomic multi-file change, automatic
  publication, Live mutation through change sets or remote transport.

**R2 · Trial remainder sizes (Partial).** Linux debug
`48e76b2458dadd7c07868a81ae79e0f9daa4f07f451321b4268b864c0499a2b2`.
Seven targeted adapter and Draft cases, `rust-trials.py`, `rust-resources.py`,
Clippy and Dylint passed. Measured expired and promoted registrations,
staging with and without payload, and retired sparse data with a hard
link and external symlink. A 600-level tree returned unknown. Busy,
replaced or unverified attempts were refused. No reclaimable-space or
memory controller claim.

**X1 · Matched channel capacity (Partial).** Linux debug
`b2c5b79d97b18abaa0989df96c7a88dd6451bc37f8586b9fc0c818da569981f2`.
34 local peer tests, two host integrations, queue and channel PTYs
(including narrow and plain views), Clippy and Dylint passed. A 384-byte
limit showed 356 unescaped transform output bytes. Additional disposable
CLI checks covered odd spare hex bytes, four versus five length digits
and no capacity for disabled, unavailable or incompatible rules. No
exchange store was created by inspection. Excludes device and bridge
execution; this estimate does not test queue admission.

**W1 · Approved preferences recovery (Partial).** Linux debug
`eefbe4ac07cbbf0f7e83b9106e28a33502e8c29c689bb570f9d4edfe15fe478d`.
Eleven focused Draft integration cases and seven configuration units
passed, plus CLI Clippy and Dylint. `config explain --preferences`
worked with broken defaults and broken or missing local input. It kept
approved pins after a channel update and retained Live and Draft peer
policy. A stale socket survived export; migration, transfer, adoption
and checkpoint markers blocked it without cleanup. Local recovery only;
this does not reconstruct the original source text or a profile catalog.

**X1 · Receiver-local comparison (Partial).** Linux debug
`f1ab48266fdc36441d1fa3a411423289f3c2bc8da2da68362c4ebfb77da8ad90`.
The queue PTY compared matching and same-length differing saved files
after removing the checkout copy. The sender's view did not change.
Missing points, wrong side, already consumed offers and expiry before
display refused. Failed output did not consume the offer. The real
PINC/Vera note test refused Compare before invoking a missing helper,
then delivered the note normally after the helper was restored.

**X1 · Saved file references (Partial).** Linux debug
`569bca863e2b5a3d968d06813585c9096712c8dcc9405493a7479bad063c8129`.
The local peer queue PTY reviewed a saved fingerprint after the working
file changed. No digest appeared in the queue. Receive did not create a
file or checkpoint. Checked 32 KiB and one byte over, links, type/path
mismatch, quotas and revoked approvals. Existing note delivery passed
with the real PINC and Vera helpers. A combined crash command timed out;
all five `rust-peer-crash.py` cuts then passed in split Draft and Live
runs. References are local only; this is not cross-device delivery proof.

**R1 · Verify a base and delta together (Partial).** Linux debug
`9b778a3ba1fab994a542529abca69aaaa57fb5332d9c6c98c627e4c838e999af`.
`rust-cold-git.py` removed the source registry before preview. Draft
and Live previews matched the original export receipts and subsequent
archive lengths. Failed output left no destination. Full and incremental
restores preserved Git index, worktree, home, history and tool pins.
Focused tests refused a wrong key, base or pin, malformed frames,
invalid inventory and occupied output. Same machine, separate roots.

**R1 · Repair cost before writing (Partial).** Linux debug
`ab5e476581af5133716df21e3cbf27b78dbef3525cadf5316940df7c7d7952de`.
22 transfer/resume tests and two CLI adapter cases passed. Preview on
a read-only payload preserved the damaged inode and bytes, predicted
actual repair writes and accounted for matching and mismatched torn
tails. Covered fully staged short final chunks, cancellation, bad pins,
oversized staging and damaged published files. No independent disk or
physical copy-on-write allocation guarantee.

**R3 · Removed protections (Partial).** Linux debug
`a6d2a51d9a9ca071247eb43cb24bf2c15f07489f399499267bdca7fab3667141`.
The classification test covered all 25 provider combinations, historical
receipts and contradictory loss records. In `rust-restricted.py` an
empty Container → Process switch required separate startup approval.
Both Transitions PTYs showed the image-toolchain loss without private
paths or image digest. `rust-rebuild.py --provider container` verified
same-provider image replacement and rollback. Classification is not
a runtime qualification of every pair.

**R3 · Settings to migration (Partial).** Linux debug
`ea81d2f5b1fc97033feed7ffb84a766ca497ed1f56d94006076830f23d5bcc3b`.
`rust-restricted.py` passed the proposed target arguments to an actual
Process → Container migration and verified its pre-change archive.
An unapproved shell proposal did not clear the required startup override.
Live, manual Full VM and a comment-only change reported their respective
prerequisites. `rust-approvals.py` covered unsupported names, wrong
digest types and uninstalled targets. Syntax checks do not qualify a VM.

**W1/R3 · Next open under a proposed migration (Partial).** Linux debug
`0d1f3ea7668a7c89a992f473bd47ac108e3d9149149eb9a5a8ec41cd4a027bd7`.
A redirected prompt refused cold Process open both stopped and with an
abandoned scope. A fresh typed approval used only the approved Process
Draft. Reattaching preserved the shell variable and scope under a
changed proposal. Full status and Next open disclosed migration without
the candidate image. Compact status kept its original schema. Verified
with `rust-approvals.py`, profile settings PTYs and `rust-stalled.py`.

**R2/R3 · Trial identity and VM upgrade (Partial).** Linux debug
`23144b4efbfa5be9d2fd0c6fca46bdbf3585d93cf730a19cf0256968b44cea2b`,
prior Rust controller
`2673bf592d6262afc632b333789fa00c7b07a9dea69745cc7741f9e25054b900`.
`rust-vm.py --case upgrade` rejected an occupied UUID before retirement.
After a forced publication failure, automated provisioning could not take
the retired source's destination. The outer command timed out during
recovery. A separately guarded continuation on the same disposable
registry finished the original confirmation, verified the backup,
refused both old starts and replay, recovered indexed, dirty, untracked
and home data, verified Beginning and confirmed shutdown. Not a single
uninterrupted pass or a Go compatibility run. `rust-trials.py` on the
subsequent debug build also admitted unrelated IDs, rejected enrollment
collisions and checked the 16-retained boundary before staging.

**R2 · Cancel a Trial command (Partial).** Linux debug
`5758f5a0bef7d8efbbce21936d66718b3684f99e6c231b06d25ba2ce9de206c9`.
A sleeping child and its shell stopped after an exact request. A sibling
ran independently. Blocking receipt publication left an observable file
and a `lost` result with the generated ID. A concurrent shared reader
also saw `lost`; inaccessible locks failed. Cancelling that abandoned ID
while another command ran left the new writer intact. The v1 adapter
disconnect and transfer drills passed. Older attempts without a scope
epoch can still report `cleanup_pending` conservatively.

**R2 · Trial run budgets (Partial).** Linux debug
`645b8307fd23379aea061abbc9e92208f13489d9e0ae93a10ab8f7b5cb43fddf`.
`rust-trials.py` checked exact per-stream capture, zero and truncated
output, invalid limits, timeout, same-ID replay, altered argv, missing
receipts and sibling separation. A two-second Trial expired before a
300000 ms task budget. The host still read both its timeout and the
preceding successful run after `/dev/full`; one marker write survived.
No aggregate memory or storage guarantee.

**W6 · Peer Undo with independent triggers (Partial).** Linux debug
`07879b6b55c36b9696bbbc888d518e0a1a2fc57b84d6ef20dbb67f7432392958`.
With only `restore` enabled, `rust-peer-crash.py` withheld a file unique
to Beginning. Neither preview nor confirmation allowed acceptance in
Live or Draft. After repair, `/dev/full` still yielded the exact Undo
command on stderr. All ten interruption and receipt cases passed.
This does not reserve space for a later Restore.

**W1/R2 · Shortcut and Trial recovery (Partial).** Linux debug
`3d1c089f280b316b30200ae6b7ac0064793d46ba73fa673aec79880f63c8b8e8`.
Nested quarantine and return agreed with `default --show`; a changed
ancestor default invalidated approval. A redirected path withheld the
prediction. A malformed legacy guest record did not block interrupted
capture recovery by UUID. `rust-trials.py` matched file and lost-output
Undo IDs to the parent journal, rejected a missing retained manifest
and a missing protected object under pre-Restore capture, then previewed
Undo after repair. `rust-peer-crash.py` passed ten Live and Draft cases.
No physical disk failure or remote execution.

**W1 · Folder opening prediction (Partial).** Linux debug
`c96d8ba681fcf0b47195aa4084e1f53b55baa191021ba5ce7648ed54b1ff507b`.
`default --show` agreed with a 110×30 PTY for a renamed default and
a nearer nested binding. A sibling ambiguity and a replaced directory
refused implicit selection. A synthetic legacy-only binding selected
its ID; two equally near legacy bindings returned `legacy_ambiguous`.
Draft tests covered stale birth time, older default records, hidden
parent choices and active versus retired legacy overlap. No VM boot.

**W1/R3 · Unapplied barrier changes (Partial).** Linux debug
`9601481a2dc45eb2c8cb37bc4e12dcabe328052c556e75e259250c9df009f2fd`.
`rust-approvals.py` paired an uninstalled Container with a lower retention
limit. Field inspection still showed the source and expiry impact.
Refresh refused, queued `open` plus fresh Enter cancelled, and both
`rust-palette.py` Settings views hid the image. A fresh typed `open`
in a 122×28 terminal entered the approved Process, wrote only to the
Draft and left its lock unchanged. No new image ran.

**X · Local decision recovery (Partial).** Linux debug
`ae2e2b713bc66b70b70ffaf15cbab9a3f6409e10bd54ad207b70b0cc6be50256`.
`rust-palette.py` case `peer_queue` used `/dev/full` at offer, release,
receipt and cancellation and followed the exact exchange commands. A
second CLI drill repeated output loss with a saved file and a Wasmtime
three-byte projection, then rejection. A third Bay saw no row; the sender
saw staging, not rejection. No remote delivery claim.

**W6 · File acceptance recovery (Partial).** Linux debug
`3b6f5f0451896e826111c436ce8e6a9bd9786b130c68d83c9ac4482ef7fa858a`.
`scripts/rust-peer-crash.py --bay target/debug/bay` passed ten Live and
Draft cases. A missing cleanup manifest blocked import. A full output
device after acceptance still gave the receiver an exact Undo preview.
After interruption before inbox acknowledgment, Undo and two more lost
replies, the review remained distinct from acknowledgment. Neither
recreated the file nor exposed payload hex or the path on stderr.
Local peers only.

**D2 · Isolated checkpoint inspection (Partial).** Linux debug
`113f6147d5f4c51e45cef39e6bfeea1962270268c6362cb660e8fe588d5c5845`.
With `retain=1`, `list --point` distinguished protected, expired and
latest IDs. Draft tests `latest_summary` and `encrypted_conversation`
withheld the requested or another manifest. Losing Beginning refused
combined preview and an already reviewed confirmation without adding
a journal, capture marker or restore stage. The intact selected journal
still imported separately. This does not repair damaged storage.

**R3 · Change startup at cutover (Partial).** Linux debug
`a2445aa59f0cbff6e1dce0e640a4a86f6beb1154da649e11517e3c386b23b187`.
Delegated `scripts/rust-restricted.py --bay target/debug/bay` exercised
Process → Container. The inert backup kept the previous exec arguments;
the new workspace chose a project-root shell. Different startup consent
was required for manual and automatic entry. An unresolved Pi switch
blocked preview without retiring the selection. A separate inherited
Pi entry at `project:/nested` rejected stale approval after an edit and
kept the inherited setting under the new override. No model or VM run.

**D2/D5 · Everything and Undo (Partial).** Linux debug
`83dfa62b95e7f834ab208dbbc4975c5353a1323afa1b1e78167aa6dac69f0278`.
`rust-palette.py` case `mixed_history` confirmed no receipt for matching
files at 60×12, then reviewed a changed Draft and used the displayed
file Undo at 210×42. Both the original selection and imported journal
survived. Live and Draft CLI runs with `/dev/full` recovered the new
ID and Undo receipt. In a disposable 160×42 Live History PTY, break at
`bay::actions::restored_receipt`, withhold `history/` and continue.
The import result page showed the journal ID, reopen and no-replay
instructions before any refresh. Returning history revealed one receipt.
Synthetic Pi-format journals only.

**D2 · Checkpoint output loss (Partial).** Linux debug
`672068a4d6f26d4376c96589d28083e08f2763e7fbeac5f0c2ea7cc02f8a64bf`.
In a disposable Process Draft, redirect stdout to `/dev/full` for plain,
labelled, paired and running saves, Reset and Stop with a checkpoint.
Compare each stderr result to History. Before Stop, `bay -i --id UUID`
then **h** showed the running save's ID and label in a PTY. Explicit
Pi-format conversation Create and Reset retained verifiable encrypted
sessions. `scripts/rust-stop-race.py` passed lost replies, no-save Stop
and rejection of missing, malformed and stale receipts. Not a model run.

**D2/D5 · Restore receipt loss (Partial).** Linux debug
`e08821aaceed31a13a9c50120547facbf04e8febdd3f64022ff79c82f184105d`.
`lost_restore_output` redirected selected Restore, unchanged Restore
and Undo to `/dev/full` in Live and Draft. The diagnostic identified
each committed receipt and its working Undo preview; no-op added none.
Separately break at `bay::actions::restore_result` and move the disposable
Live history directory aside. Bay identified the committed host write,
warned to reopen and directed the operator to receipts without replay.
Returning history and confirming Undo recovered the previous bytes.

**R2 · Committed Trial results (Partial).** Linux debug
`2f2d7f8669718a8daf7deb0c0e6884d5da14ccfdc4504a8c364f97241bf79fa9`.
`scripts/rust-trials.py` under delegation lost stdout to `/dev/full`
after creation, import, promotion, discard and both staging and retirement
cleanup. Checked the reported ID and durable effect for each. Expiry
refused a new promotion preview. Separately, promote a one-second Trial,
let its two-second sibling reach expiry, then replay the original
confirmation. Same UUID and project bytes; both Trials discarded.
This requires a working diagnostic stream.

**R2 · Trial source identity (Partial).** Linux debug
`8e6df75daeda73a5fa9ec5ade8896fdbedaf103237bf28c76defd413284b826e`.
`scripts/rust-trials.py` under delegation withheld each of two manifests.
An intact selection remained reviewable; missing latest never fell back.
Expired IDs and consent from before a Reset reusing `origin` failed;
a fresh approval succeeded. The bound parent correctly refused Reset
without paired read permission, so the positive Reset used an independent
folderless Draft. Offline Process only, not a disk quota.

**R1 · Export receipt delivery (Partial).** Linux debug
`56d12db85570ee583aabda1843ac4a34d5e3558222b46ec3bee6746f36582db8`.
`scripts/rust-cold-git.py` redirected full and incremental export receipts
to `/dev/full` for both modes. Full verification remained recorded and
independently checkable. A new delta to a different path recovered the
workflow without advancing the full record. In a separate disposable
registry a directory occupying `last-export.json` caused a distinct
recording error; the published archive passed `verify --receipt`.

**R1 · Reconstructed archive receipt (Partial).** Linux debug
`76a1fe61682b8c11c199f376be6442b6f55f1c17c16fe20af86d9651562bd683`.
`scripts/rust-cold-git.py` compared Live and Draft `combine --receipt`
with pinned `verify --receipt` and independent SHA-256 after deleting
the source. With stdout directed to `/dev/full`, the command reported
publication and a separate Verify recovered the receipt. In a disposable
Draft, break in `publish_checked` immediately after `publish_open` and
truncate, overwrite in place, or overwrite and restore mtime. All three
GDB cases refused without a receipt. This checks publication, not
future media durability. Retain the pin separately.

**W4 · Filtered history windows (Partial).** Linux debug
`352a482bd1b36877e29cf6ff8f53f80aa1976e483e58c7c5cab03c9c590201d3`.
`checkpoint_pages`, `latest_summary` and `managed_session_round_trip`
covered empty intermediate pages, a missing later manifest, changed
filters or pins and actual conversation coverage. `rust-palette.py` PTY
cases `protection_change` and `history_pages` passed. The CLI bounds
manifest reads, not index size or the full console history.

**R1 · Live incremental recovery (Partial).** Debug
`31c36fdcbebbf8e27bcf1115081d650dcebf5014bc05675be499f2cdc17837b6`.
`scripts/rust-cold-git.py` exercised all four combinations of Live/Draft
and full/incremental export through source deletion and offline recovery.
`live_delta_requires_registered_root_and_external_media` refused a key,
base or output inside the Live folder and a private replacement root.
Same-host, stopped-writer evidence only.

**R1 · Exact incremental export (Partial).** Debug
`d00a15e7b5df71d1599d6c6e19ec4c6ff7c53dac89cf0f9f438d0d6d84d53c6c`.
The cold Git drill compared ciphertext length and SHA-256 against the
export receipt, used that pin on the replacement side, and checked that
Resources still identified the previous verified full archive. A wrong
base pin refused without output. `bay-transfer` also rejected another
encryption of the same base and file destinations ending in `/`, `/.`
and `//./`, while directory import still accepted a trailing slash.

**R1 · Pinned incremental recovery (Partial).** Debug
`416922eebe15f784b778423ee19fe8efe18d99d808fe1f222001f029ff1def11`.
The cold Git drill now reconstructs the Draft from an exact base and
delta after deleting the source. A different valid delta for the same
base failed without publishing. The selected delta recovered the current
index and unstaged edits before a replacement registry existed. Live
still uses a full backup. Transfer tests also covered malformed pins,
wrong keys, fresh encryption of the same base and incomplete frames.

**W2/R1 · Offline input diagnostics (Partial).** Debug
`c202ffb0c5dca0c94f4ba4aad4c553567a7d8f43fc1fc12292fc844d2c655c92`.
The cold Git drill now checks the affected slot and expected digest
on missing-artifact refusal. Removing the verified file under GDB
immediately before the final bundle stamp check also exited 1 with the
expected SHA-256, not success or a private path. Bundle tests covered
linked and mismatched objects separately.

**R1 · Cold Git and tool reconstruction (Partial).** Linux debug
`5b87b94cf443788ab263e2acc27cfe56410dd698c2a75fbe91c7575ea2f900af`.
With a private delegated cgroup, run:

```sh
systemd-run --user --scope -p Delegate=yes -p MemoryMax=10G -p MemorySwapMax=0 -p TasksMax=2048 \
  python3 -IB scripts/rust-cold-git.py --bay target/debug/bay
```

Both a Live original and a Draft survived deletion of the disposable source
registry and source folder as offline, unbound forks. Checked HEAD, exact
current index bytes, divergent index and working files at three points,
ignored and untracked files, private Vim settings, SSH exclusion, absence
of inherited routes, and inherited and new history. Withholding one tool
after preview blocked installation. After restoring the pinned bundle and
removing the transfer media, the two staged ELF fixtures ran at their
absolute sandbox paths with distinct exit codes. Same machine and host
toolchain; not an independent device, real harness or conversation test.

**W3 · Selected account withdrawal (Partial).** Debug
`5b87b94cf443788ab263e2acc27cfe56410dd698c2a75fbe91c7575ea2f900af`.
Two selected synthetic grants and a third unselected one. After removing
the synthetic account definition and header file, kill the host under GDB
at the second `revoke_record`. Inventory distinguished the two remaining
matches. Replaying the original approval failed; a fresh single-target
withdrawal left only the unselected match. The account CLI fixture also
covered replaced policy inodes, changed selection, busy policy and audit
locks, and surviving direct routes. An audit failure can leave a withdrawn
route with an uncertain receipt. This isn't a provider-side revocation.

**W2/W3 · Route withdrawal on executable change (Partial).** Debug
`a35cb04db97f505d0738b4b4048f296c2af6f4dd3a8cf2d1506ad286a3d510d2`.
`tool_exchange_and_service_approval_cannot_inherit_each_others_reviews`
covered a new grant after upgrade preview, lost policy body, contended
lock, reapproval, full rollback and stale route plans. With a real
`recipe --replace` paused at `bay_sandbox::tools::stage` under GDB,
concurrent `grant-model -n` refused with no plan; after publication it
reported the new tool revision. Synthetic endpoint only. No claim of
per-process authority inside a Bay.

**W2/W4 · Partial tool inventory (Partial).** Debug
`6002964d0753927bf5811c3243f9c57b21241c0800ebd8ea82f2849f935e4b45`.
In `scripts/rust-palette.py` `tool_review`, a missing shared executable,
standalone ELF and invalid descriptor were distinguishable together.
Wrong replacement bytes showed an unverified expected hash. Returning
the original recovered verified status without starting the Bay.
No provenance or publisher verification.

**W4 · Structured Git readings (Partial).** Debug
`097a5ffd045206d54b9f6613f3a75974bcb9716581789ebe3febc77ac6dc3cbd`.
Local tracked GitHub fixture, initially clean and one commit ahead, then
one untracked path. JSON counts and observation times agreed with the
labels without exposing refs. The documented jq selection included an
unborn repository and an unavailable Draft, excluded a non-repository.
Plain PTY `git` distinguished a fresh reading from a failed inspection.
No network request or evidence of remote freshness.

**W4 · Git observation custody (Partial).** Linux debug
`3d08b04ed11907eb655a8f530ac3937ff0dbb91711ef7c9dc47ae5149aede43b`.
`git_observation_never_labels_a_held_or_recovering_tree_as_current`
tested transfer, settings, migration and history markers. In a delegated
disposable Process Draft, pause `status work --git --json` under GDB at
`bay_core::git::probe::parse`. Replace the stopped checkout directory,
or Stop and Start a running Bay while paused. Both formerly clean samples
returned `unknown` without a timestamp. This does not freeze a live tree
or detect arbitrary edits to files within the same checkout.

**W2/W4 · Tool inspector (Partial).** Linux debug
`a53e34f9f535eda96778709925f030f37231376ca96c85415d64b2cefb95d99e`.
`tool_review` in `scripts/rust-palette.py` opened a disposable stopped
Process Draft through the palette, **V** at 60×12 and plain `tools`.
It checked the staged fixture's digest, distinguished a dangling tools
directory from an empty installation, and confirmed the original recipe
and stopped state. No provider, guest image or tool launch involved.

**W2/R1 · Pinned tool installation (Partial).** Linux debug
`a5eae85122c9bdc2df90de70275e6a3b4dd13dbe214c7e04239e1d101aca81d3`.
`bay-cli --test draft recipe_bundle` refused both directions of approval
reuse between pinned and unpinned installs. A whitespace-only manifest
change after preview left the destination recipe unchanged. Restoring
the exact approved bytes allowed installation into the other registry.
The source pin must come from an independent trusted record.

**W2/R1 · Registry-free bundle verification (Partial).** Linux debug
`f77bd39db9c4c91315fba2fe5c727f58f16f5256f2ef0f381df51b26ffc596fe`.
`bay-cli --test draft recipe_bundle` withheld the source registry and
checked a shared executable under two names against the original
manifest digest. Verification rejected an incorrect digest, edited
manifest, missing, substituted, linked and extra files, and independently
pinned invalid barrier combinations. A restored copy verified and
installed into another registry. OCI and gVisor checks covered manifest
structure only; no image, binary publisher or runtime was authenticated.

**W2 · Single-tool replacement (Partial).** Linux debug host
`6b55f09bc6d69b70f3054e9ebec35f4b2e333ec1cbd3a3ba0eee96046a158a96`.
Six focused `bay-cli --test draft` cases covered replacements, removals,
bundle reinstall, changed artifacts, legacy siblings and quarantine.
Under a delegated scope, enroll two empty Process Drafts with `true`
in the OMP slot and a second `true` in the first Draft's Pi slot. Use
`recipe --replace` to switch only the first OMP to `false`, then back.
Cold `exec` returned the expected codes for all three slots both times.
The interrupted-review control changed the approval generation without
changing directory timestamps. These were ELF fixtures, not production
harness compatibility tests.

**W1 · Portable Git seed (Partial).** Debug host
`383b1b975f4c361f42110b381eeb8d5b2279d740db24908329f65a93aa955f8f`
passed `scripts/rust-clone.py --interrupt` under a delegated scope.
Two independent disposable registries on one Linux host used the same
seed with different workspace UUIDs and route names. Wrong URL, changed
commit, unknown version, extra credential field, non-private file, missing
grant and first-registry approval were refused without upstream requests.
After fresh review, both SHA-1 and SHA-256 checkouts matched offline.
No private history, permission, login or offline Git objects travel in
the recipe. This did not test a second physical machine.

**W1/W5 · Offline clone verification (Partial).** Debug host
`8916f36b41bf892f81d9a1f696f35790d207031b7aefe4fdbed875fa093b72db`
with `scripts/rust-clone.py --interrupt` in a delegated scope. Discard
the SHA-256 install response, compare HEAD without another request.
For both Git formats, revoke the grant, pin the clone, distinguish a
wrong commit and a dirty matching checkout, Restore empty Beginning,
then Restore the pinned checkout and verify all retained points. No
additional upstream requests. This compares the local commit, not the
remote state or the integrity of every file.

**W3 · Required routes during clone (Partial).** Debug host
`d6a1ab95bc59967fb4d0c6c93f861fab76e1ee12d02be56e6b0bbcaa426194f2`
passed `scripts/rust-clone.py --interrupt` in a delegated scope. A second
approved fetch naming the same upstream could not satisfy the required
route. Both preview and confirmation refused before HTTP. Balanced
(SHA-1) used a synthetic header; Restricted (SHA-256) rejected credential
configuration and the local witness observed no Authorization header.
Withdrawal blocked the next launch plan. No external account used.

**W1 · Private clone listener recovery (Partial).** Debug host
`3f59c0af5fd7b3f16aa9b45dfe860afa35b56b6d9361c2c3624dcc8551b5e3f8`
passed `scripts/rust-clone.py --interrupt` under a delegated scope.
Both repository formats left an inactive socket inside the killed
attempt. Confirming cleanup removed that socket and staged copy, and
the next checkout succeeded. Focused broker tests refused public staging
and accepted a private path longer than the Unix socket address limit.
This covers the clone listener only, not ordinary interactive listeners.

**W1 · Interrupted checkout (Partial).** Debug host
`897ce129626d800f3f0804ebe4c86235d45ad8b40d7c1ae748f66f0621ec03e6`
passed the same clone rehearsal with a blocked smart-HTTP response.
Emergency cancellation and abrupt controller loss both left the empty
project and history intact. Emergency shutdown distinguished retiring an
abandoned scope from finding an already inactive Bay. The operator could
review and discard only the abandoned staging attempt, then clone again.
This exercised process loss, not power loss.

**W1 · Reviewed folderless clone (Partial).** Debug host
`6abbf0b97befd3ad92d8a1e1e5e2e579dcb230a36fe7051d43006ffff3bcf68a`
passed `scripts/rust-clone.py --interrupt` under a delegated scope for
SHA-1 and SHA-256 repositories. Real local smart HTTP exercised offline
review, replaced approval, wrong tip, detached HEAD at and behind the
branch tip, a sibling `release/HEAD`, a transfer hold, late competing
files, and withdrawal under GDB after checkout. Successful installation
kept the private home and history unchanged, tracked the default branch,
and passed a manual save and verification. No external provider, VM,
multi-branch checkout or automatic credential renewal was tested.

**W4 · Group coverage console (Partial).** Debug host
`27b996e10c27e3ccaeeb96791c25172cf36e18fea0276f3ab046cdd33bb16851`:
`group_review` in `rust-palette.py`, focused catalog and group cases
and CLI/catalog Clippy and Dylint passed. The palette, 60×12 shortcut and
plain command omitted sibling IDs from the detail pane. A private PTY
under GDB refused stale counts after a membership change during replay.
The journal cursor did not advance from viewing. No remote calls required.

**X2 · Group observation coverage (Partial).** Debug host
`3fc72ec5d2bb15fd53389bb4a00069bae20417ab06288fad549bf3acf4b92b23`:
four query cases, group CLI integration, isolated scoped DefraDB fixture
and catalog/CLI Clippy and Dylint passed. Missing and unknown remained
different. Quarantine retained last observations. An unrelated missing
projection row blocked the verified group report. Pausing at
`bay_catalog::query::coverage` in GDB and replacing membership via
`group update` produced a retry error with no report. No live probe.

**X2 · Catalog continuation (Partial).** Debug host
`6d4e5a6c35b1b10808e89d895d1e187418757610faaff4660430135a11844cad`:
eight focused catalog tests, disposable CLI continuation and conflicting
`--after 0`, catalog Clippy/Dylint and `private_defra_scoped_projection`
passed. The isolated DefraDB.rs service refused a stale result, returned
the new observation after rebuild, then returned no duplicates with the
same token after replacing the in-memory node and principals. A changed
selection, truncated or divergent journal failed locally. Synthetic
operator scope only; no remote authority or production replication claim.

**W7 · Group fork evidence (Partial).** Debug host
`e7df4238f725f536698a58bf5d25ee9a2cfb87a2579a0d308796c4afa4cd8f22`:
`whole_group_fork_publishes_one_independent_offline_registry` and CLI
Clippy/Dylint passed. The two-member recovery rejected edited historical
names, busy ancestry, pending capture and an unrecognized Restore stage.
A later rename preserved the original mapping. Local consistency only.

**W7 · Preview continuation (Partial).** Debug host
`b124eb0aed2e40258d4590ccdfc7d64557f1318ec342c004ff07a0fffeb20682`:
21 transfer cases, two adapter tests and transfer/CLI Clippy and Dylint
passed. Three focused cases reran with extra pin and cancellation checks.
A torn 13-byte suffix reduced the next MiB write by exactly 13 bytes.
Wrong and missing pins failed. Preview distinguished paused, staged,
completed, cancelling and cancelled copies without publishing or reclaiming
the payload. This is a local estimate, not a reservation or custody change.

**D5 · Quarantine guidance (Partial).** Debug host
`2ae3b3fc55a931dc73821f69baaa18d33b1ab2b84ac9a38034692f22ce089d68`:
nine Draft tests, CLI/history Clippy/Dylint and the `rust-palette.py` trash PTY
case passed. Both consoles showed withdrawal before recovery for combined
orphaned approval and capture, then recovery after withdrawal. An invalid
marker withheld guidance; viewing left the marker and approval untouched.
With two archived entries, locking one history or removing its index
withheld that entry's counts without hiding its neighbor.
This is not authorization or a complete restore check.

**W3 · Lost route policy (Partial).** Debug host
`ef6358e1cb4d41c497f47bc5c329f520d4da4c1b957e31bb29e0d2bd7a2b7cb6`:
five broker, six Draft and four console cases, `rust-routes.py` and
broker/CLI Clippy and Dylint passed. With an outstanding managed approval, both
a missing policy and a standalone replacement blocked listing, broker
startup, new grants and migration admission. Explicit local withdrawal
allowed a fresh grant. Quarantine fixtures checked changed approvals,
absent or empty legacy bodies, nonempty refusal and separate restoration.
Private-kernel registration fixtures permitted all-route withdrawal but
not grants. No guest boot or provider-side revocation claim.

**R4 · Quarantine across an upgrade (Partial).** On Linux x86-64,
the earlier extracted host `2673bf592d6262afc632b333789fa00c7b07a9dea69745cc7741f9e25054b900`
was interrupted after the first of two Apply and Absorb writes. That
binary quarantined each workspace itself. Debug successor
`22f3ce5a876f21ed34bab92e9699e5fdadf10bc1f92b95a38a14cf3836d14bbf`
preserved the pending receipt, restored registration without starting,
reversed exactly one write and rejected stale approvals. Absorb included
a synthetic capture marker. Missing path or pin, wrong pin and identical
binaries were refused. The ordinary 16 interruption cases also passed.
This is one forward upgrade, not a rollback or independent-machine proof.

```sh
python3 -I scripts/rust-exchange-crash.py --bay "$successor" \
  --legacy "$previous_host" --legacy-sha256 "$trusted_previous_sha256"
```

**D5 · Unfinished quarantine (Partial).** Debug host
`22f3ce5a876f21ed34bab92e9699e5fdadf10bc1f92b95a38a14cf3836d14bbf`:
eight Draft cases, one group case, trash PTYs, interrupted purge, CLI
Clippy/Dylint and `rust-exchange-crash.py` passed (six forward, six Undo,
four recovery cuts). Legacy quarantine was simulated after interrupted
Apply and Absorb; the latter also carried a checkpoint cleanup marker.
Re-registration preserved the pending journal. A 0755 Restore stage
remained untouched until separate checkpoint cleanup. Not a cross-version
binary or power-loss test.

**D5 · Guided offline fork (Partial).** Debug host
`f07a294b95f65aeb077ffa158ecbb7f0bc4a19a6b6201a752b40c7f79865dd6c`:
six Draft and two group cases, `rust-palette.py` import and quarantine
PTYs and CLI Clippy/Dylint passed. A fresh registry displayed the CLI
plan ID, rejected a wrong pin and a name taken during review, cancelled
without publishing, then recovered unsent bytes and selected the new UUID
without starting it. Same host, separate registries; not independent media.

**D5 · Quarantine discovery (Partial).** Debug host
`547b60761615241770df42ab2afa3a007febf0f8fcd7a245e4001693d62e9ab7`:
three trash tests, `rust-palette.py` trash PTYs, `rust-routes.py`,
CLI Clippy and Dylint passed. With no active Bays, both consoles
showed the retained UUID and a separate Restore preview instruction.
A disposable purge killed at `bay::trash::finish` showed committed
cleanup without leaking its retry confirmation or offering Restore.
The CLI confirmation completed cleanup. Not a power-loss test.

**D5 · Shared original review (Partial).** Debug host
`04a66614d72c2200954a55c83db22ed6c335f3c02548a0e7dd9e8d10a7bcd242`:
two client tests, one adapter test and execution/CLI Clippy and Dylint
passed. A four-member report with reciprocal but different neighbors
for the same original was rejected. Correcting the graph allowed it.
This validates a report, not exclusive access.

**D5 · Live original identity (Partial).** Debug host
`556e87a7efa038fec03a88eb94952faa50eb047634d1ec3304b652050c64b572`:
five Restore tests, ten CLI Live/mode cases, one writer case and
history/CLI Clippy and Dylint passed. Synthetic creation-time mismatches
on each side before and after exchange took precedence over invalid tree
contents. Both trees survived. Legacy markers, successful recovery and
Undo were exercised. No forced inode reuse or power-loss claim.

**D5 · Registered writers (Partial).** Debug host
`105c418c63d051ab08d7d8255b36f0f07b6171faede1bea59796e0070e439e6b`:
two group tests, one adapter test and reconcile/CLI Clippy and Dylint
passed. Live and exchange observations under a held directory lock
distinguished replacement, symlink and return of the enrolled folder.
Nested warnings survived replacement. Not proof against inode reuse,
external activity or a change after inspection.

**D5 · Encrypted copy preview (Partial).** Debug host
`d45d380142c01347e5c56f61f0e6c2e8ce49d4a194f3c4717ceb0d309139b7e7`:
20 transfer, two adapter cases, transfer/CLI Clippy and Dylint passed.
A disposable CLI export preview created no journal or output, reported
the independent archive digest and led to a byte-identical pinned copy.
Tests compared predicted and actual manifest length, checked one byte
below reserve, a torn source, pin mismatch, occupied output and extreme
chunk ceilings. Local filesystem only; no bandwidth measurement.

**D5 · Cold group consistency (Partial).** Debug host
`97be4ed047c158d0f04ee50c56cd529955d9a2c67dbf5a6e40c5f8780453ab7b`:
22 focused checks passed across history lifecycle, Draft, groups, adapter
and three explicitly enabled native age cases. History and CLI Clippy and
Dylint passed. Pending exchange, capture, Restore, contradictory Live
ownership and history contention blocked readiness without repair. An
orphaned inherited Restore stage affected only its member. The manifest
kept the previous digest with multiple Undo receipts. No live migration
or independent recovery claim.

**D5 · Running custody holds (Partial).** Debug host
`a26d8562d7f8e05677f312f75c9ea0fbb1be10e26d535f9df3c15954dcdaa9b2`:
six adapter and four runtime tests, `rust-console.py --stop-review`,
`rust-grace.py` in normal and delegated scopes, CLI Clippy and Dylint
passed. A real writer PTY retained input and declined a pending handoff
after a hold blocked approval. CLI and adapter batch jobs kept visible
edits without a Stop checkpoint; repeating the adapter operation returned
the original `lost` receipt. This tested Process, not power loss, a due
timer under hold, an OCI runtime or a VM.

**D5 · Stopped history during transfer (Partial).** Debug host
`1180cba58b638f575ac58ef6c450eff5ce48d2214a480abd308c0136bddb1a9b`:
25 focused Draft tests, History Reset/Budget PTYs, `rust-approvals.py`,
`rust-trials.py`, all six `rust-peer-crash.py` cuts and history/peer/CLI
Clippy and Dylint passed. A hold appearing at the CLI Reset prompt or
console confirmation preserved the old timeline. Settled reads remained
available during transfer, interrupted reads left recovery pending, and
neither endpoint could accept a held file offer. The test required a new
offer after revocation. This does not qualify cross-machine transfer.

**D5 · Manual checkpoint consent (Partial).** Debug host
`d54787417b962b2ab7dc3d7c719a8414ff4913626f25490efe159a0c23283c22`:
three history reviews, six focused Draft cases, legacy settings approval,
history/CLI Clippy and Dylint passed. `scripts/rust-peer-crash.py` passed
six Live/Draft cuts. Before and after exchange, custody holds left the
stage untouched; a direct checkpoint after release recovered the right
side and preserved a single reversible receipt. The storage and warm-save
PTY cases passed on the preceding build; the final storage run stopped
before admission (memory full avg10 1.12). No pressure override or claim
of final-build PTY qualification.

**D5 · Reset warning and receipt (Partial).** Linux debug `1318aaada441c3349fbbf142c7b7d27ef5556fe6a240219a0b45faebf24ccb20`. The isolated storage drill rejected a stale Reset approval when only projected file usage crossed the warning threshold. A 60×12 History PTY on low storage displayed both the warning and the signed change measured by `checkpoint usage`. The healthy `rust-palette.py` history reset, two focused Draft cases, storage recovery, CLI Clippy and Dylint passed. Retiring bytes do not fund staging.

**D5 · Scoped file estimates (Partial).** Linux debug `40f30615828ba7866d20b2c2279673e66ca3f93f37be7afdd98808842e1f216c`. `rust-storage.py` held free space 32 KiB above the warning boundary. A 64 KiB new file projected 17 missing 4 KiB pages with framing and invalidated the healthy preview, without losing prior points. 13 focused history unit, 42 capture/hybrid/lifecycle/session and five Draft cases plus history/CLI Clippy and Dylint passed. Covered paired sharing, hard links, abandoned objects before and after recovery, missing deployment, packed vs chunked and unchanged addresses. This estimates file objects only, not encrypted session or metadata allocation.

**D5 · Checkpoint reserve at publication (Partial).** Linux debug `af8213176863cc6da94b5cb7f106c834b408cd435af189e405511eafaa15412b`. `rust-storage.py` committed Apply on an isolated tmpfs with only the reserve left. The dashboard kept the receipt, reported needed and available space, and warned not to repeat Apply. The host received one change, the previous protection survived and exactly one receipt existed. Disk and publication tests simulated late block and inode loss, exact fit and overflow. Capture, lifecycle, hybrid, session, two Draft cases, storage recovery, CLI and history Clippy and Dylint passed. This is not a quota reservation or a physical power-cut test.

**D5 · Desktop watch (Partial).** Linux debug `a07ad50fcb924b449750a39d9d4003afa2fcb4827e88711555fa7ff0d5473d60`. A disposable producer saw concurrent enrollment, refused `watch --git`, exited on pipe closure and stopped before sending any rows from a replacement registry. Two model, one inventory and two desktop Draft tests passed, as did CLI/model Clippy and Dylint and inspector Clippy. `tools/inspector/compare.py --watch` on private Xvfb exercised both renderers through reordering, rename and name reuse under a filter, removal, reselection and disconnect, including WebKit's command UUID via AT-SPI. Not a full-fleet latency result or a command bridge.

**D5 · Desktop capture contention (Partial).** Linux debug `4fcb735f827cbcef7ab8553da248f37afad089730c67be4f5789b8faa6694bc2`. With a 4 KiB pipe blocked on a 6,376-byte desktop snapshot, a second process enrolled an offline Draft. The original capture decoded with 20 rows; the next had 21. One inventory and two desktop Draft tests, CLI Clippy and Dylint passed. Registry membership and storage replacement are checked, not simultaneous row capture.

**D5 · Marked Resolve (Partial).** Linux debug `b10e009e8bccd9e597cf2e9e46c7ee1249bfc215aa30a64934e93df42dde2d13`. 19 transfer and 13 focused Draft cases, `rust-palette.py` marked, narrow and guided exchange cases, `rust-workspaces.py --exchange-only`, CLI and reconcile Clippy and Dylint passed. Both directions combined ordinary changes, independent edits, skipped paths and an explicit deletion in one receipt and reversal. PTYs exercised marks across empty filters, a queued approval, drift, two saved files, an expired source and preview-only Resolve. Sibling and staged merge decisions remain single-file operations.

**D5 · Emergency withdrawal (Partial).** Linux debug `7095f86bda080c9d28dc4a85da144e241a287c842beeb71537315d97549f7bb5`. Three Draft and two adapter cases plus CLI Clippy and Dylint passed. With a regular or dangling guest record, Process `emergency-stop ID --revoke` reported unverified shutdown and still removed the selected routes. The record and another workspace’s routes stayed intact.

**D5 · Damaged guest record (Partial).** Linux debug `1b5c9595cf8dd3dbe479e4c1a0f1cc411711ac650cb3bd89e5f47e7027d9d03b`. Nine Draft, four adapter and four CLI unit tests plus CLI Clippy and Dylint passed. A dangling guest record suppressed host working-tree observations and blocked cold operations; VM configuration fixtures preserved the damaged record on Start and Stop. No live VM or physical handoff tested here.

**D5 · Adapter admission (Partial).** Linux debug `0426174b0bb1550a1c5c15e2187212e27c38abfd237a7b757e5b5723105139ed`. `batch_refuses_unsettled_custody_before_read_or_mutation` and `bounded_binary_exit_receipt_is_not_authority_to_repeat` passed with CLI Clippy and Dylint. A regular or dangling transfer hold returned `cleanup_pending` without allocating a receipt or revealing the target. The same operation UUID executed after release.

**D5 · Cold admission (Partial).** Linux debug `fa3a1fce22475b7f5c40530c5a7cc5684620f291658ebc0767a9ef0468b31d35`. Eleven focused Draft tests, one cold install test, `rust-routes.py`, CLI Clippy and Dylint passed. Pending settings and transfer markers (including broken links) blocked Process Start, Exec and export without clearing a capture marker. MicroVM and full VM configuration fixtures refused Start and allowed an already-stopped Stop without launching a guest.

**D5 · Cross-command approvals (Partial).** Linux debug `005ceee04dee68d27de8be6c8a1ab08d2a3ec5e0e9d2dfa2d5ce2d5a2374e460`. `rust-approvals.py` checked explicit pinned-launch cancellation and both queued and fresh Apply, Absorb, Undo and Reset answers. `rust-storage.py` verified the low-space prompt on an isolated volume, including fresh refusal after a queued yes. `rust-routes.py`, `rust-workspaces.py --enrollment`, 21 Draft tests, 18 transfer tests, CLI/reconcile/terminal Clippy and Dylint passed. No live launcher session used.

**D5 · Line-mode consent (Partial).** Linux debug `ea4bcf294e035f2547ff141c6abc70fce74bc4e40bfb4a8516a947293cddd4cc`. `rust-routes.py` exercised complete and unfinished queued answers, quoted newlines including the read boundary, and noncanonical terminals during enrollment and preference review. No unexpected workspace or lock change. Ten focused Draft cases, `rust-workspaces.py --enrollment`, CLI Clippy and Dylint passed. This does not authenticate whoever types at the terminal.

**D5 · Settings custody (Partial).** Linux debug `08c7dc0fe5e459c34ec5ea3294ca476b61012c5849434172251adfbfd2d09671`. Eight Draft cases covered individual review, recovery and follower exclusions including broken links. `rust-routes.py` inserted a transfer hold at the interactive adoption prompt. The lock stayed unchanged and a fresh approval succeeded after release. CLI Clippy and Dylint passed. Group activation remains per recipient.

**D5 · Apply outcome (Partial).** Linux debug `9b8a599c5cac3f24e4ef2880fa48bc85973e1c3ec95b5d9b53f1939d23193a4b`. `rust-palette.py` checked the actual protected ID after a match and the reason after a partial Apply. `rust-workspaces.py --exchange-only`, `rust-merge.py`, 13 Draft cases, seven shared exchange cases, CLI Clippy and Dylint passed. The interrupted promotion test added an injected I/O error after index replacement and before directory sync. Recovery kept exactly one verified pair; this does not simulate physical power loss.

**D5 · Transfer expiry review (Partial).** Linux debug `58f93f37f60b09c30cd21a9e71b16cd9838007189595b87fec5b183d6e869220`. The history forecast test covered encrypted points, pins, reduced and unlimited limits. Seven Draft, seven shared exchange, 18 transfer and one reversal recovery case passed. `rust-palette.py` saw the conditional expiry ID and rejected approval after another save. `rust-workspaces.py --exchange-only`, `rust-merge.py`, Clippy and Dylint passed. Count estimates do not predict extra byte-budget losses.

**D5 · Exchange admission and immediate Undo (Partial).** Linux debug `f5a1517b9cfbd505c325f494d4b5c6617ce5804df0409adf201c066fd198bd0b`. Nine Draft tests, seven shared-exchange tests, one matched-protection lifecycle case and six interrupted publication cases passed. Verified held previews and approvals, receipt inspection, partial Apply followed immediately by Undo, and separate settings recovery before Undo of an older pending transaction. `rust-palette.py` added a hold between selection and preview. `rust-merge.py`, `rust-workspaces.py --exchange-only`, Clippy and Dylint passed.

**D5 · Guided standalone Resolve (Partial).** Linux debug `9ae8336450e754d303ca9593022098e3d218c48a0911427cb99138046f2e62da`. `rust-palette.py` showed direction-bound commands without running them. Both transfer keys cancelled; pure source changes produced no plan; interrupted capture and restore markers survived refusal. Verified terminal cleanup on focus, paste and Esc. `draft saved_resolve`, 18 transfer tests, `rust-workspaces.py --exchange-only`, Clippy and Dylint passed. The wizard handles one current file at a time; use explicit flags for saved input or a batch.

**D5 · Mixed Resolve decisions (Partial).** Linux debug `9c0d78c5b78afcfd786344f14d0c4809861aa4744e1b9773a71c9010d8b49101`. One recovery test, 18 transfer tests and 7 shared-exchange CLI tests passed. Both directions mixed use source, keep destination, explicit deletion and an ordinary addition. Wrong direction, repeated decisions, incomplete conflict coverage and stale skipped input failed closed. Undo restored only the writes. Single and mixed busy hints passed for previews and confirmations. `rust-merge.py`, `rust-workspaces.py --exchange-only`, Clippy and Dylint passed. Keep both and staged merges remain individual decisions.

**D5 · Private three-way suggestion (Partial).** Linux debug `8f60add046bd21b8f881c979b068b8862a42ec906274dd31a415332341bd3170`. `rust-merge.py` passed for Apply, Absorb and saved Apply. Mixed CRLF and missing final newline survived disjoint edits. Overlaps required manual resolution. No-clobber staging refused moved directories, links, registry output, changed inputs and existing files. Neither suggestion review nor publication changed checkpoint lists or transfer receipts. All 16 transfer tests, `rust-palette.py`, Clippy and Dylint passed. The operator supplies matching base bytes; `result` is private plaintext, not a transfer or an agreement.

**D5/W4 · One-file Resolve (Partial).** Linux debug `28a5ea4e1f598b9c202fcca20ab676210e6ec45668b386d2813792c4048a5745`. `rust-palette.py` exercised both directions: keep destination, queued deletion refusal, deletion and Undo, use source, disabled merge for mode and size conflicts, 60×12 paged result and hash review, changed staging refusal and a confirmed one-way manual merge. All 16 `bay-reconcile` transfer tests, `rust-workspaces.py --exchange-only` including saved Keep both, Clippy and Dylint passed. No automatic text merge, hunk editor or batch conflict resolution claimed.

**D5/W4 · Changed-path picker (Partial).** Linux debug `485d89599f68807c265f61b5d501e251b831e2d5de003b40b2bb713640bdd8e2`. In `rust-palette.py` at 60×12, Apply and Absorb each showed eleven changed paths. Verified identical long suffixes, hover without selection, inspecting name segments, click, wheel across a page boundary, Home/End, filtering to one or zero results, focus and paste cancellation. No file copied before approval. `rust-workspaces.py --exchange-only`, Clippy and Dylint passed. The list is a snapshot, not a write approval or a claim about later edits.

**D4/W4 · Separate disconnect and action consent (Partial).** Linux debug `64ee48b4d2d05d812abd764b9fce1079509f3b510da37b4c701f6a6fea14c5e8`. `rust-palette.py`, `rust-console.py --stop-review` and `rust-workspaces.py --exchange-only` passed. Queued answers did not approve Open, Start, rename, direct, palette or labeled Save, a final page turn, disconnect or Stop. A live writer remained connected after queued `Sd`, `Sdy` and `dy`, and the Checkpoint & Stop equivalents. Fresh Stop after occupancy changes passed. Clippy and Dylint passed. These checks target the terminal library, not approvals in external clients.

**D5/BAY-12 · Fresh final confirmation (Partial).** Linux debug `b3d2d365732038140db5fdbd28adad19b9406c028a0c786b658167e13efd9ec2`. `rust-palette.py` queued confirmation with file selection, return from a diff, exchange Undo, Live and Draft Restore and restore Undo. Destination bytes stayed unchanged. Fresh approvals still worked in short panes. `rust-workspaces.py --exchange-only`, `rust-grace.py`, Clippy and Dylint passed. This rejects input already queued before the final prompt; it cannot prove when an operator read the screen.

**W4/W6 · Git WIP in the library (Partial).** Linux debug `8b27f5f362cfcb2bd8e66b52c2853d17418aae0cd2952315a6cb08a369af4cec`. `rust-palette.py`, `rust-wip-publish.py` and `rust-wip.py` passed. Tested **W**, compact palette and plain mode, busy shelf, missing baseline, older acknowledgement, unconfirmed send and unavailable log. Opening the view made no requests to the local Git endpoint in either object format. Clippy and Dylint passed. No live remote, timer health, comparison with newer edits or large-bundle latency qualification.

**W6 · Git shelf evidence loss (Partial).** Linux debug `2e13329a86f53fc9a0d2033524206085dc50b60f10b3e09bd412a85a9f442beb`. `rust-wip-publish.py` with local Git HTTP in both object formats: removed superseded, latest and last-acknowledged reservations, withheld summaries and baselines, mixed shelves, rolled back a baseline and restored the pre-tick inventory without rolling back the schedule. Checked stale approvals, legacy upgrade and disabling a legacy policy without publication records. No unexpected HTTP request. `rust-wip.py --cuts`, Clippy and Dylint passed. Acknowledgements are historical. This does not detect complete shelf rollback, corruption of unreferenced file contents or loss predating inventory tracking. No public remote or personal account used.

**W4/R3 · Interrupted transfers (Partial).** Linux debug `55cc271197819a5e40f9e91c814f1b788e85ef92cd54932d4168d257e638607c`. `rust-grace.py` verified regular and dangling holds cancel automatic Stop, fresh work rearms the timer and removing the hold alone does not. Explicit Stop recorded one point. Seven unit and eight Draft cases passed, including both directions of Live/Draft conversion, interrupted transitions and refused rename, remap, exchange and migration requests preserving pending capture under a hold. Clippy and Dylint passed. The countdown fixture does not force an arrival between the controller's final two checks.

**W1 · Managed-file repair from the library (Partial).** Linux debug `85659e67f56a3d917d28aaa6e51eac4d481f8143ea5c24c913e4c59c40d405c3`. `rust-palette.py` exercised the palette and **M** against an offline Draft following a newer published revision. Separate disclosure and repair consent, cancellation, changed private bytes, dangling transfer and VM markers, interrupted capture, unsafe link, private recovery and missing-file recreation passed. CLI preview and library confirmation left interrupted capture untouched. The installed copy returned at 0400 without adopting the channel, updating the host or changing checkpoints. Three Draft profile cases, Clippy and Dylint passed. This is one conflict per review, not a bulk repair or a guest-home editor.

**W4 · Stale-open framing (Partial).** `rust-grace.py` against Linux debug `076ff8be25f37fdcdf385c19c0d254beeb0ff57c01c3d2ffe6de8a0a7ce8c7ac`. A Unix stream delivered only `err ` to a single read before the rest of a valid refusal. The earlier rehearsal assumed one read was a whole reply. The runtime already reads through newline. The corrected rehearsal requires the exact refusal, tested with one-byte packets, truncated EOF and wrong messages. Separately, all 44 nonempty incomplete prefixes failed and a stalled prefix timed out at 50 ms. A live Process controller returned 31 complete refusals during a three-second grace period, then committed exactly one empty Stop within six seconds. A disconnect alone never counts as a rejection. The original short reply was not recorded.

**W5/BAY-18 · Publication lock lifetime (Partial).** Linux debug `076ff8be25f37fdcdf385c19c0d254beeb0ff57c01c3d2ffe6de8a0a7ce8c7ac`. The intermittent `interrupted_collection_without_capture_is_not_a_ready_timeline` failure involved nonblocking reads immediately after exclusive history custody. A deterministic duplicate of the writer's open file description reproduced `WouldBlock` before the fix. With a real child held by pipes before `exec`, implicit parent close blocked both exclusive→shared and shared→exclusive admission until `exec` closed the inherited descriptor, even with `CLOEXEC`. The child stayed alive after `exec`. Explicit release by the acquiring process passed both windows. An unrelated reader or writer still excluded conflicting operations; a non-owner guard could not release the writer. No admission retries. The original intermittent run was not traced, so this identifies a sufficient cause, not every possible source of contention. Abrupt owner death still relies on kernel closure of every duplicate.

`bay-history --lib` filtered to `publication:: store:: restore::` passed 13 cases with eight threads, including the ordering regression and interrupted collection. Five history budget/lifecycle cases, three Draft cases, three `parallel_readers` cases, Clippy and Dylint passed. `rust-grace.py` passed on the final build; one earlier run failed the separate stale-open reply assertion after the budget cases passed.

**W5 · Raise a running budget (Partial).** Linux debug `19904f4c742329663f7bba7e34b4cce6ce15cb968afe51bbab1b1e97a5a38b7d`. `rust-grace.py` exercised a detached Process shell, failed required Stop, a 60×12 review, cancellation of queued confirmation, a higher finite ceiling, later removal of that ceiling and an explicit Manual Checkpoint & Stop retry. Denied stale history, unchanged-history controller restart, contended history, wrong amount, lower limits, regular and dangling transfer holds. `rust-console.py --stop-review` and `rust-palette.py` passed. Seventeen focused Rust cases passed with serial execution, including uncertain reply classification, crash recovery and abandoned staging. A parallel interrupted-collection test returned `WouldBlock`; serial execution does not establish parallel reliability. Clippy and Dylint passed. No separate OCI, gVisor or VM qualification here.

**W5 · Budget refusal (Partial).** Linux debug `5cdfc5ffd175af38d7fdab17d03b3553b884435a36402e9a3c68a3811b403008`. Six history and three Draft cases, Clippy, Dylint and `rust-palette.py` passed. At 60×12 a refused Save kept the exact reviewed charge breakdown in Enter details. An unpublished fork recommended a fresh `--budget` review. A detached Process shell with a 746-byte limit refused Stop at 1,519 required bytes including 746 protected and pinned. The primary remained active. After explicit emergency shutdown the original Beginning verified and no new point existed. This is a retention limit, not filesystem exhaustion.

**W5 · Whole-file checkpoint reuse (Partial).** Linux debug `1a9c896d966f83eaf37099d6ef275ed06b658ef0cb113d3ea6ac80766904faea`. 58 history, 17 profile, 10 Draft and 6 config tests passed, plus `rust-palette.py`, Clippy and Dylint. Tested missing and damaged objects, unchanged timers, mixed-layout selected Restore in both directions, stale approval, Undo after layout changes, receipt extraction after Reset and encrypted export to an empty registry with the source unavailable. On a synthetic 1,320,000-byte file both layouts began at 670,962 encoded object bytes. A separate host-only save and eight-byte prefix insertion added 41,990 bytes in chunked mode versus 671,003 in file mode. Both refused an impossible save without expiring history. Object bytes exclude manifests and filesystem allocation. This is not a production workload or separate-machine recovery.

**X1 · Local peer queue (Partial).** Linux debug `95c0c2effae3764c6c3caea99c9d8331638ca51e067ff136482e8058a64bcce7`. `rust-palette.py` used fresh offline Drafts and two registries. Esc, lowercase, lost focus and paste kept custody bytes unchanged. A busy peer was unavailable, not empty. Sender-only release and staged receiver review remained distinct. Cancellation preserved a signed status receipt; confirming against an invalid peer retired it even after restoring the candidate. A separate staged file showed `accept-file -n` without exposing its path or contents or writing it; rename before consent refused. Thirteen peer consent tests, two Draft file cases, Clippy and Dylint passed. Not a remote-device or network test.

**W4b/W5 · Storage reviews (Partial).** Linux debug `bc4f79b314d8193c9e91c6cf55338da178c71e35e873ca26ba665f71e80409bc`. `rust-palette.py` at 60×12 covered a contended history lock, lowercase cancellation, Reset review and stale budget refusal from Storage. A running Process Bay stayed read-only for both keys. At 100×28, history allocation and two Undo receipts matched CLI usage; Space returned to History. Three lifecycle, two Draft, `rust-workspaces.py --exchange-only`, Clippy and Dylint checks passed.

**W5 · Reset allocation (Partial).** Linux debug `d09d15d2f345998fc33afcd1d42995338aa85317130a881a4b281bb9343610fd`. In an empty Draft under `/tmp`, Reset with 512 KiB of incompressible new bytes reported +528384 history bytes. Removing that file and resetting again reported −528384. Both matched `checkpoint usage` and passed `verify --all`. This measures allocated blocks, not reclaimed physical space. `bay-history` capture, publication, lifecycle and session selections (15), five Draft tests including framed encrypted Reset with stderr on `/dev/full`, [60×12 History](../scripts/rust-palette.py), forced postcommit cleanup failure under GDB, Clippy and Dylint passed.

**BAY-11 · Stalled readers (Partial).** Linux debug `e58ab0d6c9c9c27a2e1c467478b1ac388b7a79664dcd2d8f17b7c1541da7791c`. In a delegated scope, `python3 -IBu scripts/rust-stalled.py --bay target/debug/bay`: one continuously drained viewer received 1 MiB and the final marker in 0.295 s with 15 stalled viewers and a stalled writer. Same shell PID and current frame on rejoin, one command effect, extra shell recovery and 256 KiB exit tail, one Stop point. Nine terminal/runtime tests (including two queued frames and an incomplete third), two Draft controls, console Stop review, both [Stop orderings](../scripts/rust-stop-race.py), Clippy and Dylint passed. This exercises the supervisor with real shell PTYs and control sockets, not model inference, slow initial repaint or every terminal emulator.

**D2/W4 · Lost Stop reply (Partial).** Linux x86-64 debug `d5c5ff11bdbb9974b3ed02ea5de1fb0fdc377f75831bdce32d7248ec1188b517`. In a delegated scope run [the GDB/PTY drill](../scripts/rust-stop-race.py) with `--bay target/debug/bay --timer`, `rust-console.py --stop-review` and `rust-grace.py` with the same binary. Interrupting the first response byte recovered the exact explicit Stop. Exiting the shell before the selected client connected identified automatic Stop separately. Each left one Stop point; reconciliation preserved later edits. The queued CLI request waited 61 seconds through timer expiry without another save. Missing announcement or missing, stale or malformed completion did not prove success. A failed checkpoint retained a usable run; Manual without a save recovered without adding a point. Graceful Stop across `2673bf59` and this debug binary passed in both directions using disposable registries. Two Draft controls, four scope/runtime tests, console and grace PTYs, Clippy and Dylint passed. No guest, batch, power-loss or production qualification.

**R3 · Manual migration (Partial).** Linux debug `921ce3210c1ecfc7840eaa4905ef840ecee238b9a342d73044f2502a5327cdb7`: `scripts/rust-vm.py --case manual-migration --bay target/debug/bay` passed with the paired shell. Process → microVM → Process retained manual entry and nested cwd, guest edits, F6 reattachment and healthy history without writing the original. Missing/symlinked cwd, unsafe state directory, absent downgrade consent, manual Full VM and deleted remembered cwd refused. All six directed Process/Container/gVisor manual Open routes passed. 39 entry, four migration/portability, three Draft tests, four guest tests under umask 002, Clippy and Dylint passed. An earlier fixture suffix blocked teardown; stopped census confirmed before retiring its disposable home. A separate final-shell/Stop race produced a connection reset; waiting only on the workspace lock also timed out. Explicit Stop closed the isolated controller. Not evidence of reliable automatic shutdown.

**Native recheck blocked.** Debug `draft-omp` missed the 15-second terminal deadline; emergency shutdown and cleanup confirmed. Optimized `ab85ec6fc2764eaf461b8fbea3282e5fd9c5829cb2b89a9cee72968fae9286f0` refused at admission before `draft-pi` (full memory PSI 1.58); no subsequent guest run. Repeat both native cases on a quiet host before qualifying the shared terminal reader. No model turn.

**W2 · Rollback tool verification (Partial).** Debug `a2018bd25f7a8e3029d26e114f3e82ff562ecfdbff793889dd8be2bd7791e107`: four Draft controls, delegated `scripts/rust-tool-cost.py --bay target/debug/bay --mib 1 --samples 3`, Clippy and Dylint passed. Checked quarantined and Trial pins, rollback, altered unpinned executable, symlink refusal, undisclosed stray filename, pruning and independent reinstall. No publisher identity or missing external recipe validation.

**W5 · Reset receipt survival (Partial).** Debug `6adb30f3577f7888c6f93235fb3b9e9889e167efdfc295ed8a1be0c3b0eddb57`: seven history and three Draft tests, palette PTY, Clippy and Dylint passed. SIGKILL at marker, manifest, staged index, rename, publication and both collection steps preserved the old or new verified paired generation and receipt-only bytes. Missing Undo data after review blocked replacement. A GDB PTY exercise obstructed capture-marker removal after commit: History reported protected Beginning and pending cleanup. Restoring the marker and reopening settled cleanup; `checkpoint verify --all` passed. Not a power-loss test.

**W5 · Start new history (Partial).** Debug `265cdd52fe23a1bde9a3600a292a42757ffaeef42adb755154895e57659e85d0`: five history, three Draft, palette PTY, Clippy and Dylint passed. At 60×12 the console matched the CLI digest, rejected early confirmation, bracketed paste, interrupted settings and changed contents. A refusal retained the selected filtered row. Separate PTYs exercised Live, paired Draft, absent host approval, focus loss, pins and wrong-case confirmation. Editing a synthetic Pi journal during either terminal prompt invalidated approval. Fresh encrypted Beginning verified. No real inference.

**W5 · Detailed rolling review (Partial).** Debug `b5daf12cf23f8179091ad70430de3f6ef31b6379003b1606c90baf3ce12371eb`: three session and four Draft controls, the palette PTY, Clippy and Dylint passed. Explicit reviews showed escaped labels without introducing a second `Review ID:`. A separate host-only and paired exercise preserved the entire list on adoption. Compact explanation omitted both private labels. Detailed and compact serialized impacts matched.

**W3 · Saved account inventory (Partial).** Debug `34f25e7ac8bac876755f8a6a2690a30894632ea1227fde03bc16010fa9928af2`: one binding, three broker and four Draft checks plus Clippy and Dylint passed. Two Bays retained different counts after removing the binding. Corrupt or missing policy bodies with outstanding heads produced partial results and nonzero exit. A disposable Git exercise distinguished push and fetch after removing both inputs and returned no matches after withdrawal. No provider calls or real credentials.

**X1 · Peer publication clock (Partial).** Debug `302d40bdc17767fb9bb9098c039685d3c8738c4463418a0c3663cf7a16dc453f`: 30 peer and device controls, two CLI file scenarios, Clippy and Dylint passed. Successful previews and signed replies retained a later publication second across reopen. A repeated clock change withheld the unstable view. Restoring the original registry owner after a mid-review replacement did not restore the previous release plan. Local fixtures, not independent machines.

**X1 · Combined local peer review (Partial).** Debug `6cc9d713c6f8b262ed656d05245111226ef5add06580ff83063b5a31de277600`: 18 peer controls including PINC/Vera, two CLI file scenarios (Live and Draft), Clippy and Dylint passed. Three local endpoints exercised opposing directions, unreleased offers, contention, mixed deadlines and clock rollback. Changed approval, removed channels and outstanding guest custody invalidated old plans. No cross-device queue or placement claim.

**W1/W5 · Proposed rolling-limit warning (Partial).** Debug `e3de806276fff8648f42011ac4f3d1908ab87e2ed7eb63db8bd96e847d851233`: two session and four Draft controls, `scripts/rust-palette.py`, Clippy and Dylint passed. Both Settings surfaces counted an encrypted point at risk. A held history writer produced an unavailable estimate. Under delegation an active Process with a pinned checkpoint, a rolling save and a byte budget reported one at risk, zero encrypted, without IDs or labels. No configuration adoption during inspection.

**W5 · Paged Pin and Unpin (Partial).** Debug `ba5a73d92ec6009a8480d4e0f427a1181454e7ba2a90434d4b0976b813854a09`: three Draft tests, `scripts/rust-palette.py`, delegated `scripts/rust-workspaces.py` with `--exchange-only` and separately `--pi-only --pi .build/pi-bin`, Clippy and Dylint passed. At 60×12, the pinned filter showed a loss outside that filter. Early **y** and confirmation after resize cancelled. A fresh final-page approval expired only the oldest eligible rolling checkpoint. The disabled-pinning message remained explicit.

**Committed-source development check.** A fresh GitHub source archive of `e4c00e5144810cdf7bcf475ad7eaebd97a84f654` built offline with `--locked`, an empty target directory, four build jobs, no incremental compilation and no debug symbols. Under the delegated 10 GiB guard, 21 history tests (publication, restore, tree, budget and usage), 11 CLI tests (access, palette, adapters, Draft and native age) and `scripts/rust-palette.py` passed. Debug executable `05a6502e2a6af5f6f3d46bef6705f482315011b9382ad7b945c06a7f4659e389`. This does not qualify the frozen candidate.

**W5 · Budget changes in History (Partial).** Debug `08e9d6099d8cb1bf07e9eeeb6aa6d4ae8983ba70033ad994ea8029029407edfe`: eight history/session and three Draft cases, `scripts/rust-palette.py`, Clippy and Dylint passed. At 60×12 the CLI and console review IDs matched. Premature approval, lowercase confirmation, an intervening save and a limit below the protected minimum left the policy unchanged. A wrapped label imitating an expiry kept its continuation mark. A confirmed reduction expired three points; `unlimited` did not resurrect them. Withholding a restore Undo manifest during confirmation reported committed expiry with cleanup pending; restoring it allowed reopening. No physical reclaim guarantee.

**W3/W4b · Sealed input review (Partial).** Debug `7a34e1ae5bd7bfe2b3b4e78f5cfd2bfcd3b15fe91b77b8963b2a80b89fa6c8b0`: four access/palette cases, two native age inventory and withdrawal cases, `scripts/rust-palette.py`, Clippy and Dylint passed. At 60×12, **K** distinguished cuts before and after withdrawal publication and reported missing completed captures when the local directory was moved aside. No revision, slot, fixture content, digest or private path appeared. The panel does not decrypt or repair ciphertext.

**W7 · Terminal observations (Partial).** Debug `0e126851beaaf50692aa1fbf08b8076cb4cde72c161909c788521ebf9fccd8f6`: four execution observation cases, six adapter/Draft cases, delegated `scripts/rust-resources.py --require-memory`, `scripts/rust-wip.py` (Draft and Live), Clippy and Dylint passed. A 2.1-second GDB delay after sampling withheld the first response with `timed_out`; the next request returned stopped with no session fields. This tests local observers, not remote attachment.

**W7 · Broker traffic reader (Partial).** Debug `d835e7727ef465429910c86bb457542a95d035b26b807bc0d190211d2ce1c724`: six execution/CLI traffic and adapter cases, `scripts/bay-delegate python3 -IBu scripts/rust-resources.py --bay target/debug/bay --require-memory`, Clippy and Dylint passed. The typed reader rejected counters or epochs on all four unobserved states. The separate pipe matched the CLI before and after a denied request across two cold runs. Delaying a sample by 2.1 seconds in GDB produced `timed_out` without payload, followed by `stopped` on the same connection. These are broker socket totals only.

**W4c · Last verified export comparison (Partial).** Debug `bc1c93af85aa6bff92b3f6f5e937685bc9599aedb44f731fba666d1b57e103e7`: five Draft/parallel-reader tests, eleven history controls, `scripts/rust-resources.py` (memory controller unavailable), Clippy and Dylint passed. PTY and JSON distinguished a match, busy history, interrupted capture and Reset reusing `origin`. GDB paused after receipt A; budget change, verified export B and restoring the exact previous index produced a null comparison with receipt B, then false on refresh. The index does not establish working-file freshness or archive availability.

**W3 · Sealed inventory reconciliation (Partial).** Debug `f15a1abcb969ef95110c80458ef5d1bd379d240d1da62ced9f3903e44ad1d673`: all ten `bay-cli --test sealed -- --include-ignored` tests with native age, one Draft and three group kit/backup controls, both withdrawal crash cuts, Clippy and Dylint passed. Withholding completed revisions blocked group backup preview and confirmation; restoring the original directory restored the review. Unknown outcomes stayed unknown. Verifying a restored kit did not count as local capture. Partial directories fail receipt checks; this does not detect loss of both records.

**W3 · Interrupted sealed withdrawal (Partial).** Debug `c2eca5ff7b7dccb5a0793dd9e1b4c5f957c9839f9dbd10a45f446d0448d9ad36`: `bay-cli --test sealed -- --include-ignored` with native age (nine tests), one Draft kit case, three group backup/kit cases, Clippy and Dylint passed. In a disposable registry GDB killed `sealed withdraw` before the directory rename and after parent sync before completion. Both cuts retained an unknown intent, refused fresh and stale direct export, invalidated the old group backup approval without creating an archive, and accepted withdrawal recovery. Signed kit tests also covered stale inventory with completed and unknown audit decisions. Not protection against rollback of both stores or earlier external copies.

**W5 · Retention minimum (Partial).** Debug `dc7c29a97288d08d6583b07355843fe878a991037c5755da63f1c71b32a16cb2`: eight `bay-history` lifecycle/session cases (`budget usage rolling reset_counts`), three Draft budget/pin/fork cases, `scripts/rust-palette.py`, Clippy and Dylint passed. An exact minimum fit with shared Undo; one byte below the pinned minimum refused. History Storage agreed with `checkpoint usage` at 60×12. The minimum is not a prediction of physical free space.

**W5 · Approved checkpoint compression (Partial).** Debug `5c2c29da045750e1b81d2e35199a01873da69fb991e5e552180c4b18f2589ca6`: six Draft policy cases, six CLI config cases, 17 profile tests, `bay-history` capture/lifecycle/session (35), `scripts/rust-palette.py`, Clippy and Dylint passed. Restore/publication/tree controls passed 13/13 with `--test-threads=1`; the parallel run returned `WouldBlock` once in `interrupted_collection_without_capture_is_not_a_ready_timeline`. Missing version-5 locks refused Undo capture before any marker or exchange.

On the same synthetic 1,320,000-byte alternating random/space file, Beginning used 670,962 encoded object bytes with `auto`, 1,320,039 with `off`. A host-only save and shifted Draft added 41,990 and 146,542 bytes respectively. Both refused an oversized save without expiring earlier points. A separate 3 MiB plus 189 byte raw file survived paired capture and Restore with raw Undo data. These are object sizes, not disk-block savings or general performance targets.

**BAY-23 · Inspect an occupied conversation (Partial).** Debug `7d83f5656421a772da70be5943cebed64e63ef62fe7472cf71ee2d86cfd266de`: `cargo test -p bay-cli --test draft --test parallel_readers -- entry_verification managed_ encrypted_conversation_is private_imports writer_contention` (12), `scripts/rust-palette.py`, Clippy and Dylint passed. Additional 60×12 OMP/Pi drills removed a journal or held the workspace lock after the warning, then retried **J** successfully. Nine concurrent offline imports preserved notes and selection. Release `3f9f32e1a525b35fd0094f802c914cbeafb6720756821adae61db18d72605213`: `scripts/rust-vm.py` cases `draft-pi` and `draft-omp` passed with stopped-guest inspection and unchanged selection. Journal validity is not proof of import completeness, file recovery or a successful model turn.

**BAY-18 · Partial · History selection.** Debug `61a3b44e39c7c17d48979eb2b23a967fafec5aa08cf5d8e49e6e324412853b33`, Linux. `bay-history --lib publication::` plus Draft and parallel-reader verification controls passed (14 cases). `scripts/rust-palette.py` verified `h v` under a shared reader, separate workspace/history writer refusal, invalid lock permissions without private path disclosure, and retry at 60×12. OMP and Pi PTYs held History open across Reset: the reused Beginning and missing manual ID refused, then a refreshed Beginning verified even with another manifest withheld. This checks only the selected point, not all history.

**BAY-19/24 · Partial · Transfer context.** Linux debug `4688c0c9b07a78e584e8bc6e86f40719650680a70eee177cd9b2ec026d3ddf86`. `bay-reconcile --test transfers`, `bay-cli --test shared_exchange` and Draft Apply/Absorb/exchange cases passed (25). Held the shared host lock for preview and confirmation; a single selected path with quotes, dollar sign and non-ASCII text was escaped outside command hints. Multiple selections and invalid paths were omitted. Released the lock and committed two files. Plain CLI and monochrome 60×12 receipts showed singular and plural correctly (`scripts/rust-palette.py` plus the two-file control). `scripts/rust-exchange-crash.py` passed 16 interrupted transfers and 10 stale refusals. No automatic retry.

**BAY-23/24 · Partial · Occupied conversation imports and narrow review.** Linux debug `1bb1d5373bc79801c1b13b0c1210e8f5b3e88c0255b0aefff9ca6f3038708e03`. `bay-entry --lib tests::snapshot`, `bay-cli` parallel readers and Draft import cases passed (27). `scripts/rust-palette.py` exercised 60×12 Conversation only, Everything, cancellation and a duplicate refusal. In separate OMP and Pi PTYs, confirm the same plan on the CLI while History awaits Y: both Y and a fresh review showed the occupied ID without replacing the journals. Nine concurrent-wave synthetic OMP imports succeeded; all nine repeated previews and nine repeated confirmations refused without changing journals or selections. Orphan sidecars and private notes were preserved.

Debug Pi missed the 15-second cold terminal deadline; the guarded drill stopped and cleaned up. Release `4a582e4ea0f7ce64d01106e24d141bad6b1d615a8a6215197f261e2685ed8a2b` passed `scripts/rust-vm.py --bay target/release/bay --case draft-pi --image .build/rust-guest-image/pi.tar` and the corresponding `draft-omp`/`omp.tar` drill unchanged. Each real guest reopened twice with a seeded journal, imported an encrypted save, refused duplicate previews and confirmations and preserved the guest selection. No inference or release qualification.

**D2/BAY-18 · Partial · Same-workspace readers.** Linux debug `fea2cd7962f14815e67fcc67669fd65ddda6c69cca86624275c1479ceeac256a`. Supersedes the workspace-reader restriction below. `bay-history --lib restore::`, `bay-cli` parallel readers, selected Draft, group, receipt and adapter-history cases passed (26). With workspace and history readers held, one file and two managed checks of the same Bay succeeded together. A pending capture instead needed exclusive recovery; held workspace or history locks returned distinct retry tags without cleanup. Releasing the locks allowed recovery. Ordinary writers retain blocking history reconciliation. Repeated the missing Live source and Live import lock tests. Five three-way checks and nine imports of synthetic OMP journals preserved private notes, selections and both originals. This is offline controller evidence.

**D2/BAY-18 · Partial · File-only verify contention.** Linux debug `bbaec9e7f34c72acc76e2795c88de90f167833779f904beaf9ace7b0f5e1847a`. `bay-cli` tests `parallel_readers`, `draft` (checkpoint provenance, receipt-only damage, rolling damage, encrypted conversation, paired fork and Live restore), `groups` (quarantine and whole-group fork): ten passed. Registry writer and workspace reader refused with a path-free retry tag; registry reader allowed both point and full verification. Invalid session options did not downgrade to file checks. With a missing Live original the settled history verified and extracted without recreating the original; pending capture still refused. This does not qualify simultaneous model sessions.

**X1 · Partial · Local review queue.** Debug `cf609b377b5846056c9a99a1130c90dabdc64a7255b3b441e410aca6fcdd8272`. `bay-peers --lib -- consent:: sender_cannot previews_are saved_file every_ceiling projection_requires` and `bay-cli --test draft -- peer_file` passed (14 tests). Checked deadline ordering, expiry and policy withdrawal while listing, hidden unreleased notes, sender privacy after rejection, no bootstrap of empty custody, unrelated third UUID and successful Live and Draft file acceptance clearing the receiver queue. Not a network inbox.

**R1 · Partial · Reconnect durability.** Debug `0c430b24dfd0d57e8ec8c2720c3b366133dccdcf4f41cedd115aafdae061fcdd`. The 18 transfer and two adapter tests below passed. `scripts/rust-settings-crash.py --transfer` repeated the eight invalidation cuts and interrupted Begin after journal rename, blocked parent sync on repeat Begin and Cancel, moved the retired journal during sync, cut a new chunk before data sync, and failed specific payload and publication directory syncs. No affected command acknowledged progress. Healthy retries recovered the cancelled state and the exact published archive. These are Linux syscall cuts, not independent media qualification.

**R1 · Partial · Absolute transfer ceiling.** Debug `dd191ecffb3b61df3597d8b432011507e2ca1ba9e0444934b4658007615011c3`. `bay-transfer --lib -- workspace::tests::transfer resume::tests` (18), `bay-cli --test adapter -- advancing_a_pinned_copy transfer_pipe` (2) and all eight `scripts/rust-settings-crash.py --transfer` cuts passed. A separate GDB drill killed paced Resume on entry to the second chunk’s `fdatasync`, then injected an `fsync` error on replay with `--through-chunk 2`. Neither acknowledged progress. A healthy retry verified two chunks without copying; raising the ceiling to four delivered identical ciphertext. Not a physical power-loss test or a persistent quota.

**R1/W4b · Partial · Group membership lookup.** Debug `66e1b13b07b19a96cfc0bbb42908a390505aa5525f360111e7373ce7aeb52a67`. `bay-cli --test groups --test draft -- removal_and_quarantine trash_` (4 tests) and `scripts/rust-palette.py` passed. Checked **G**, `:groups` and plain `groups` with overlapping selections. A rename plus name reuse while the palette was open refused the stale selection. In a disposable registry, CLI lookup worked under a shared lock, refused an exclusive writer or malformed registry, and identified a purged UUID without following its replacement. No backup or availability claim.

**W4b · Partial · Read-only scrolling.** Debug `406db41838dafe78247980b528bb4befe8ffe0e26857aacf81d2256c572eb171`. `scripts/rust-palette.py` and `scripts/rust-resources.py` passed against `target/debug/bay`. At 60×12, the wheel moved Keys over text only; motion, clicks, scrolling above the first row and unfocused input did not move it. At 39×6 capture stopped. Synthetic OMP and Pi PTYs scrolled Next open → Current journal → Next open independently at 60×10. Both also passed a resize to 60×12 before **J**, changed resume selection, stale Beginning and unresolved capture checks.

**W2 · Partial · Installed file inventory.** Debug `90956c995f0bf1ad624654f92931888f7cc3cefe8d85b1cbfc8a2321e49ce3a1`. `bay-profiles --lib -- managed profile kit repair`, `bay-cli --test draft -- managed_file profile_ kit_ tracked_tree config_recovery` and the ignored native age configuration kit test passed (12 tests). Repeated `managed_file_status` under umask 002. A newer publication and missing source did not change the installed comparison. Verified mixed content, permissions, missing and unsafe destinations, omitted seed, missing lock and interrupted installation. An empty selection returned no rows; a held workspace lock or pending update, capture or machine marker refused without cleanup. No guest filesystem inspection.

**W5 · Partial · Checkpoint pages.** Debug `76c2cca1d52d8a2b0ef47de40821dc5b8edf87ac32a30467fd65a85bdd249400`. `bay-history --test lifecycle` and `bay-cli --test draft -- latest_summary checkpoint_ resetting_paired` passed (22 tests). Concatenated mixed-size pages matched the full list across expired rows. Invalid sizes, damaged manifests on the requested page, pending cleanup and changed pin/save state refused. In two disposable Drafts, a cursor failed under a writer lock and resumed after release. It failed against the other Bay and after reset plus a new save at the same sequence. The page bounds manifest reads, not the index size.

**W4c · Partial · Pressure trends.** Debug `459a92bc795832b2d76153e033b3ebe01200303154f4fea17630637d68b8a910`. `cargo test -p bay-cli --bin bay --test adapter -- resource_view:: resources:: pinned_resources` passed (13 tests), including zero, missing, 0.04%, skipped samples and mismatched utilization. `scripts/rust-resources.py --bay target/debug/bay` passed in an ordinary delegated scope without memory accounting and via `scripts/bay-delegate` with `--require-memory`. Checked **z → p** at 50×8 and 80×21, frozen selection, scroll and return to usage, and traffic after restart. No redraw while frozen or unfocused. Not a pressure load test.

**W5/BAY-20 · Partial · Latest coverage.** Debug `8fa386712d84124557124ba907973244c7c7d139d59fd5a4df0b2f279c1e889c`. `bay-history --lib --test session --test lifecycle`, `bay-cli --test draft -- latest_summary checkpoint_ saved_changes historical_sources managed_verification`, `--test adapter -- history_observer` passed (51 tests). `scripts/rust-palette.py --bay target/debug/bay` showed a saved encrypted conversation followed by a failed capture without borrowing earlier coverage. In a disposable Draft with 80 small files added after Beginning and 20 manual saves, nine alternating CLI samples per command gave a median 34.91 ms for list and 7.43 ms with `--latest` (21,729 and 1,040 output bytes). A held history writer lock refused immediately; release returned the same latest row. Local debug comparison, not a cold-start or large-project bound.

**BAY-20 · Partial · Next open journal.** Debug `762167de7ba1f016987bde790b51465ab59aae7300e298436bb72b5319fab5fe`. `cargo test -p bay-cli --bin bay --test draft -- entry_verification managed_ encrypted_conversation automatic::` passed (10). `scripts/rust-palette.py --bay target/debug/bay` checked **p → J** and held workspace locks in both journal views without exposing the registry path. In separate synthetic OMP and Pi runs, changing the resume UUID between **p** and **J** refused inspection. Reopening at 60×12 showed the newly selected journal reason without creating a key or changing the selection. Both stale Beginning checks below also passed. These observations are not provider receipts.

**BAY-20 · Partial · Saved journal inspection.** Debug `2ec9d59b61e298fe2bc45cfe46e6a2905d7a5c93eaec34823dc2f51f3927034c`. Passed `bay-entry` snapshot tests, `bay-history --test session`, `bay-cli --test draft -- entry_verification conversation_ encrypted_ managed_ browse_checkpoint` and `--test parallel_readers` (41 tests). `scripts/rust-palette.py --bay target/debug/bay` exercised **J** at 60×12 with the working journal withheld. The saved branch reported an error without disclosing the private prefix, error message or conversation ID. In separate OMP and Pi fixtures, resetting Beginning from error to stop while History was open refused the stale selection. A fresh CLI browse reported the replacement; pending capture refused without cleanup. A recovered shell branch required both original context flags. No provider request or primary-turn completion claim.

**W1 · Partial · Global revision.** Debug `43ec8fc2b705d0280e5259104234996b0ed4aa6030bb77d7c8dc92663e44d91f`. Focused `bay-cli` configuration, enrollment, refresh, kit, adapter, fork, provenance and group tests passed (31 executions including overlapping filters). `scripts/rust-palette.py --bay target/debug/bay` and separate 98×23 and plain Settings PTYs showed approved and changed revisions, deletion and invalid input. One of two Drafts sharing a source adopted a changed global file; the other lock remained byte-identical. Comment-only edits expired ordinary and deferred-image fork reviews. With the frozen `2673bf59…` controller’s profile ledger and old review ID, simulated a bare-hash interruption before lock replacement. A different inherited retention refused recovery; the original value recovered the exact prior reviewed lock. This pins file identity and resolved settings, not a reusable copy of shadowed preferences.

**D2 · Partial · Combined restore under umask 022 fixed.** Debug `dadefb332f5593572c970ac56cdf42620a6e46d84de86acea52c2edb29edcd34`. Restore and Undo reproduced 0755 and 0750 respectively, with workspace and history still 0700. Passed 28 cases under 077 (`bay-history --lib --test lifecycle -- restore undo trial`, `bay-cli --test draft -- restore_ encrypted_conversation managed_session peer_file`, `--test restore_receipts --test parallel_readers`). Passed 16 under 022 (the ten Draft cases below including the previous combined restore failure, plus the six lifecycle cases). Live still requires 0700. No change to the independent extraction root.

**D2 · Partial · Managed verification without the Live source.** Debug `9f3e9d6e31263ec60aed584eec501fbc63914c11d639cbc961b7e7216958e221`. `cargo test -p bay-cli --test draft -- managed_ entry_verification encrypted_conversation live_history` and `--test parallel_readers` passed (12 tests, umask 077). The new synthetic Pi test also passed under 022: a held Live lock refused `--key` but not managed verification, moving the source and deleting the journal still allowed authentication, replacing the managed key refused. A separate combined conversation + project restore failed at `restore-stage` under 022. Import contention drills still denied held source, registry and workspace locks independently.

**D2/W5 · Partial · Lost Live original.** Linux debug `1f1f81ee78052492da6c6c12ccf383adf89464090bac0002930dba838094773a`. `cargo test -p bay-history --lib --test capture -- live extract`, `cargo test -p bay-cli --test draft -- live_ saved_changes paired_capture host_capture full_checks checkpoint_` and `cargo test -p bay-cli --test restore_receipts --test parallel_readers` passed (24 tests). From another directory after deleting a synthetic Live original, list, receipts, file verification and extraction of Beginning and a later checkpoint worked without recreating the folder. Save, Restore and extraction with an unresolved capture refused. In a private user and mount namespace, moving the original then bind-mounting its subdirectory elsewhere did not admit extraction through that alias. Independent 8 MiB tmpfs extraction recovered the exact file; both mounts were released. No conversation-key recovery or missing-registry claim.

**W5 · Partial · Capture-time notifications.** Linux debug `5c712c8a1a045988216a3ca7d47ebf5e78f6d4f5d6b59f888fd7bd38328a75d8`. Repeated the late-write commands below (62 tests), including disabled watches, failed additional registration and watched directory deletion. All five same-length races were refused both at `Store::stage_event` and at `bay_history::tree::ChangeWatch::check` after metadata checks. At the latter breakpoint 4,101 round trips renaming `a` to `b` and back exceeded the nominal 16,384 event capacity. Publication refused, index unchanged. A fresh save and `verify --all` succeeded with no file changes in `diff ID --parent`. No event types were recorded; no claim of complete delivery, persistent active indexing or atomic snapshots.

**D4/W5 · BAY-20 · Partial · Saved changes.** Linux debug `7924447b12591300454693c92c81e5f9f6e9b3dbb54a586c01a00f93ee6899e8`. `cargo test -p bay-history --test lifecycle --test session -- diff paired`, `cargo test -p bay-cli --test draft -- saved_changes paired_capture checkpoint_diff host_only` and `scripts/rust-palette.py --bay target/debug/bay` passed. History **D** at 78×12 showed saved changes, not newer unsaved content. Pressing Y did not restore. Covered missing Live original, capture marker preservation, expired and host-only parent, Beginning and incompatible flags. Rename `a` to `b` between saves; withholding either manifest refused the comparison, returning it restored the same add/remove report. No attribution to individual agent turns.

**D5 · BAY-19 · Partial · Shared original recovery.** Linux debug `f47003d4850986483aff0990137337c0c34d20b561aca4a044b64ae365e9553e`. `bay-reconcile --test transfers`, `bay-cli --test shared_exchange` and `bay-cli --test draft -- apply_ absorb_ exchange_` passed (25 tests). The synchronized race had one shared winner, one refusal and an independent commit. Covered foreign, busy, stale and conflict reviews, replay, Undo and failed protection. `scripts/rust-exchange-crash.py` passed 16 interruption cuts and 10 stale refusals. Two additional GDB runs interrupted Apply and Absorb before the second `transaction::install` with two Drafts bound to the working directory. Following the printed receipt and Undo commands selected the interrupted UUID. Recovery restored both files and the other Draft had no receipts. Disposable file operations only, not concurrent model runs.

**W5 · Partial · Late changes during checkpoint capture.** Linux debug `bd9b89c4457d07854aefe8356f6f4a380071cdb3f3a2c850f4a80ec7c3f1dd0f`. `cargo test -p bay-history --test lifecycle --test session --test capture --lib` (48) and `cargo test -p bay-cli --test draft -- paired_ checkpoint_ managed_session_ capture_ apply_` (13) passed. GDB at `bay_history::store::Store::stage_event` replaced `unchanged` with `NEWERWORK` in place after reading the files. Workspace, host, both sides independently of paired saves and Draft reset refused publication. The history index stayed byte-identical; the concurrent edit survived. New reviews saved and verified. Eight identical-root substitution checks also passed. This detects changed metadata, not writes after the final pass; external writers still need to be fenced.

**W1 · Partial · Whole-section inheritance.** Linux debug `39547c6b339f69fe2295384e5883c607295a0b8c33beff683355db6ceb18cd04`. Global input checks below plus `cargo test -p bay-cli --test draft -- enrollment entry_approval entry_command plan_` passed. `bay config explain entry` and `barrier` distinguished a manual Process proposal from hidden exec and Container defaults in a disposable registry. Synthetic provider locks exercised both directions between Process and each other provider without installed images, including the microVM manual and nested shell projections. No VM launch or migration qualification.

**W1 · Partial · Global input availability.** Linux debug `25e0bf14d3924415a614bf4d8299647af0c3bfd1e55aa54f22291016bfef1be2`. `cargo test -p bay-cli --bin bay --test draft -- config:: broken_defaults historical_sources malformed_configuration explain_attributes configuration_kit config_recovery profile_head enrollment_discloses` passed. Replacing missing defaults with either a dangling or a resolving symlink blocked enrollment, preview and confirmation of a previously reviewed change. The approved lock stayed unchanged and readable; restoring the original regular file returned the proposal to current.

**D4/D6 · BAY-20 · Partial · Explicit journal reason.** Linux debug `2edf6834705aadc7b7fd545046a0fa305219fc64c12e5f27d146f5f2c3f2784f`. `cargo test -p bay-entry --lib tests::snapshot`, `cargo test -p bay-cli --test draft -- entry_verification conversation_ encrypted_ managed_session`, `--test parallel_readers` and delegated `scripts/rust-palette.py --bay target/debug/bay` passed. Next open from another bound folder kept the selected UUID in the inspection command. Restore review at 60×12 showed `error` without private output or provider text. Synthetic OMP and Pi: save two assistant siblings (error then stop), append auxiliary usage linked to the error, then checkpoint. A subsequent unanswered user message returned unknown. The encrypted preview and new imported journal both reported the original error, not the sibling's success. This checks redacted journal statements, **not** a trusted outcome, a new inference run or evidence of file edits.

**D2/BAY-18 · Partial · [Parallel verification and managed import](reference/rust.md#save-and-bring-back-work).** Linux debug `74218689908e7a7d60527937df962b77e13549d6e30af660c832aec1c3ef3432`. `cargo test --locked --offline -p bay-cli --test parallel_readers` holds a registry reader across both three-way waves. The Pi-format control checked imports into three different private homes, two sharing one original. Checked exact imported bytes except header identity, unchanged source, unchanged selection, replay refusal, workspace contention and four wider operations that must still exclude registry readers. A separate Live drill held the original, registry and workspace exclusively in turn: each confirmation refused with the corresponding busy tag and `retry=review`, leaving one journal. Re-preview and confirmation after release succeeded.

Offline OMP v3 format control: three stopped Drafts with distinct selected journals and private notes; Beginning plus three encrypted manual saves each. Keep the registry shared lock held, release three processes together by name five times for `checkpoint verify --all --include-session`, then confirm one independently reviewed `restore POINT --session-only` per Bay together, newest, oldest and middle in separate waves. Repeated with and without a valid 255-byte title record. **Per variant:** 15/15 checks reported four points and three authenticated conversations each; 9/9 distinct imports preserved all bytes except the header ID, previous journals, private notes, selected IDs and host files. A malformed unpadded title fixture had no managed conversation and did not count. Synthetic stopped journals, not native app execution, concurrent model calls or new D4 evidence.

**W7/W5 · Partial · [History pipe](reference/rust.md#recent-checkpoint-events).** Linux debug `4f3eab7f27dad81ca87114ad69d21a2827db7e4316b77a0467369f08b3147ba5`. Repeat `cargo test -p bay-execution --lib -- history:: trials:: status::`, `cargo test -p bay-cli --test adapter -- observer trial_inventory pinned_resources open_pipe`, `cargo test -p bay-history --lib publication::` and `cargo test -p bay-cli --test draft -- desktop_snapshot browse_checkpoint`. Checked seven retained saves with only five visible, private label omission, busy writer, nonempty input, wrong operation, missing permissions, rename and interrupted cleanup. Plan and Recovery PTYs warned without removing a dangling capture marker.

In a disposable registry pause `bay_history::store::recent_events` for 2.1 s in GDB: `timed_out` with empty output, then a fresh reading on the same pipe. Separately pin one manual save and make three more. Kill Unpin at `bay_history::store::Store::collect` after the retention index commits. No capture marker remained. Observation returned `setup_failed` without changing the index; a normal save finished cleanup and the same pipe returned four retained points. This is metadata observation, not payload verification or controller qualification.

**W4c/W5 · Partial · Project filesystem capacity.** Linux debug `6de4b38b071a844e547c5c29a9027374edfdce9c6d203d6f858fa40603e10554`. Delegated `scripts/rust-resources.py --bay target/debug/bay` passed storage PTY, cancellation, sparse and open-unlinked files, unreadable descendant, replaced Live root and simulated guest/migration custody. Live enrollment refused a different mount. In an isolated user and mount namespace, place a fresh registry and Live project together on a private 32 MiB tmpfs with 2,048 inodes. `resources --storage --json` matched `statvfs` bytes and inodes and both low flags were true. Available bytes before writing, after writing 2 MiB, after unlink while open and after close: 33,521,664 → 31,424,512 → 31,424,512 → 33,521,664. This demonstrates shared capacity, not general reclaimable-byte attribution or a VM disk result.

**W4/W5 · Partial · Private text viewer.** Linux debug `8badf6994d109eb3cfc84ecc9589282fc70056788f41a5e3b66a481beebef9d7`. Delegated `scripts/rust-palette.py --bay target/debug/bay` exercised cancellation, escaped ANSI and bidirectional control text, and an exchange-enabled Draft with distinct saved host, saved workspace and current bytes at the same long path (78×12). **h → x** and **h → X** showed only the requested saved version. Separate disposable runs replaced Beginning by confirming a history reset in another terminal during each path prompt. Both selections refused without displaying either version. Terminal recording remains outside Bay's control.

**W5 · Partial · [Capture root identity](reference/rust.md#host-and-paired-checkpoints).** Linux debug `953fe1bb046b16221c1238f680bc33a4db2e0d5ac47e3f0689d87e17bb536d60`. Run `cargo test --offline --locked -p bay-history --test lifecycle approved_capture`. For Workspace, Host, Paired and Reset use a fresh exchange-enabled Draft. Replace a selected directory with a metadata-preserving copy after preview; repeat with a GDB pause at `bay_history::store::Store::stage_event` during confirmation. All eight substitutions refused, with no change to the retained point list. Restoring the original directory, previewing again and verifying the new save succeeded in each disposable registry. These checks cover distinct device/inode identities, not inode reuse or concurrent edits within the same directory.

**W5/W4 · Partial · Saved file browsing.** Linux debug `709ac4d396b068f399af2cab3f2c3ece2b087d81fe9b047462739cccb5d24405`. Run `cargo test --locked --offline -p bay-history --test capture`, `cargo test --locked --offline -p bay-cli --test draft -- browse_checkpoint paired_capture inventory_includes` and delegated `scripts/rust-palette.py --bay target/debug/bay`. A reused Beginning invalidated the selection; pending recovery blocked inspection. Escaped UTF-8 text passed at 64 KiB; oversize, NUL, invalid UTF-8, Git administration and links refused. In a disposable exchange-enabled Draft put one distinct file on each side and 260 extra empty files in the Draft. Save Paired, then Host. At each save use **h → W** and **h → w** in a 130×26 PTY. The sides stayed distinct, no bodies appeared, six omitted entries were reported for the paired workspace (262 via CLI), and Host alone had no workspace fallback. No extraction or writes to either tree. This is stopped inspection, not a live filesystem browser.

**W5/R4 · Partial · [Checkpoint provenance](reference/rust.md#save-and-bring-back-work).** Linux debug `484a5d7669`, host SHA-256 `1959983611d0157b90f92afdbe44ec079f8d77a8e2e47c116279ea1b00bf7876`. Repeat in disposable delegated scopes:

```sh
cargo test --locked --offline -p bay-history --lib --test capture --test lifecycle --test session
cargo test --locked --offline -p bay-peers --lib -- file_receipt consent
cargo test --locked --offline -p bay-cli --test draft -- checkpoint_ managed_session_ restore_ paired_ protection_moves verified_export fork_ live_backup
python3 -IB scripts/rust-console.py --bay target/debug/bay --stop-review
```

73 Rust cases passed. A pending edit did not change the approved fingerprint; adoption changed the next point only. Missing deployment locks refused both reset variants without losing prior points. The console showed the original generation after rename. Image digests were checked with synthetic locks, not guest boots. For mixed-history compatibility, use the prior Linux host `2673bf592d6262afc632b333789fa00c7b07a9dea69745cc7741f9e25054b900` **only in a throwaway registry**: enroll an empty offline Draft, save one edit, compare both binaries' lists, save a second edit with the newer host, then attempt list and save with the old host. Both old operations refused; the new list retained the unchanged older records without invented provenance and `checkpoint verify --all` passed. The separate [cold rollback drill](reference/rust.md#rehearse-an-upgrade-and-rollback) passed with those two hosts, including independent rescue of newer work. This is not a downgrade or an independent-device restore.

**W2/W4 · Partial · Profile inspection on the same build.** Run `cargo test --locked --offline -p bay-cli --test draft -- tracked_ profile_head group_review` and `python3 -IB scripts/rust-palette.py --bay target/debug/bay`. Four cases and private PTYs passed. Same-size edits appeared in `watch --once --files`; replacing a tracked directory with a symlink withheld the partial report. Neither adding a sibling nor publishing a candidate changed the installed files. Both Settings views distinguished following from pinned and withheld malformed or mismatched revisions. No desktop notification delivery claim.

**R2/W7 · Partial · [Trial staging](reference/rust.md#try-changes-without-sharing-a-home) and [parent observer](reference/rust.md#read-only-trial-inventory), same build.** Run `cargo test --locked --offline -p bay-execution --lib trials::`, `cargo test --locked --offline -p bay-cli --test adapter -- trial_inventory` and delegated `python3 -IB scripts/rust-trials.py --bay target/debug/bay`. The observer excluded a second parent's Trial, survived registry contention and refused execution. For each of Create and Promote, repeat with a new disposable project, stop the confirmed command at `bay::trial::publish` in GDB and kill it either there or immediately after `finish`. All four interruptions left a reviewable attempt. Holding the directory lock or substituting the payload blocked deletion. Fresh `cleanup --staged` review removed only scratch, the published result survived where present, promotion retry returned its reserved identity and parent verification passed. Temporary registries were removed. No machine power loss, live model or cross-host proof.

**D0/D4 · Operator trust boundary · Open for mixed-trust deployments.** The private-server checks below used disposable state under one test UID. They demonstrate reviewed targeting, not authentication of a human or protection from unrestricted programs sharing the operator UID. [Operator prerequisites](operator-boundaries.md#before-opening-a-rust-bay-from-herdr) apply to the CLI and terminal adapters. Separate-login deployment, trusted terminal custody and independently enforced policy or start locks have not been qualified here. No personal account, permission or terminal changes are part of these drills.

**X1/W4 · Partial · Peer channels snapshot.** Linux debug `925f927927c228ba87314a209255f5ed2ef2095da9e966840a302fa76678d75d`. Run `cargo test -p bay-peers --lib -- channel projection_requires`, the two `peer_file` Draft tests, and delegated `scripts/rust-palette.py` and `scripts/rust-routes.py` with `--bay target/debug/bay`. The direction matrix, asymmetric limits, changed approvals, busy peer, empty Live policy and mismatched transform pins passed. A real host PTY showed the transform requirement without pins in the picker and plain view; narrow paging worked. No new custody directory appeared. The device-status case left the existing authority unchanged. Fixtures remove disposable registrations. This checks configured agreement, not current ledger state, remote access or transport readiness.

**X1 · Partial · Local inbound Live file.** Linux debug `063c0b9a95c2bb36b9ef590b196bc91991e2a92a1363a977a5d99724663052f8`. [Operator protocol](reference/rust.md#offer-a-saved-file-to-another-draft). Run `cargo test -p bay-peers --lib -- --include-ignored` with `BAY_PINC_BIN` and `BAY_VERA_BIN` pointing to the optional helpers (29 passed, including the separate helper test). Run `cargo test -p bay-cli --test draft --test restore_receipts -- peer_file restore_ live_restore`, the `bay-history` restore unit tests and the delegated `scripts/rust-trials.py --bay target/debug/bay`. Disposable Draft and Process Live receivers saw an inert offer, private vs original destination, exact bytes and a reversible addition without moving protection. Rejection, busy or replaced original, aliases, expired consent after staging and later edits refused. Both sides of directory exchange recovered; the replacement lock excluded a competing writer. Dropped inbox publication reported the committed receipt, and retry after Undo did not reapply. These tests use temporary directories, not external writers ignoring locks, real power loss or peer file transport between machines. Live outbound and automatic channels remain refused.

**W4d · tmux and Zellij from the action picker · Partial.** Linux debug `09d1deb30de7edf290d906f59c17e8e3642c30f2ff65798f1faae3c4fc4e53de`. Repeat the three private launcher scripts below plus `scripts/rust-palette.py --bay target/debug/bay`. Search, cancel, new view, separate `open` and focus by registration passed. Grouping tmux during creation left the window list unchanged. Replacing the tmux executable or either registration during inspection refused focus. Emergency stop after detach left the disposable Bay stopped. The first Zellij fixture redundantly requested focus on an already focused pane and got no confirmation. The test now observes the selected tab directly and moves away before testing standalone Focus. No claim of idempotent repeated focus or atomic Zellij layout changes. Fixtures remove private registries and servers. Gentrix and cross-client layout changes remain unqualified.

**W4b/W4d · Herdr from the action picker · Partial.** Linux debug `b6d9c1f05aed9a107246e947ac3977cb0cbdbcf5cf2f94d45e7ef281ebdb7d39`. Under delegation, run `scripts/rust-herdr.py --bay target/debug/bay --herdr "$HERDR"` with `pyte` and Herdr 0.9.5, and `scripts/rust-palette.py --bay target/debug/bay`. A private server and monochrome host PTY exercised disabled actions at 34×7, paged reviews at 60×12, early confirmation, Esc, resize, focus loss with queued input, separate in-tab consent, renamed tabs and detached work. Replacing a registered pane, renaming the Bay or restarting the server during review refused the old selection. No automatic fallback. Both fixtures cleaned up; Herdr still lacks atomic compare-and-focus.

**W4c/W7 · Batch observations · Partial.** Linux debug `de807623488cbc096236116bdad5d03a78b98ac0208f705c275a6e8f67b3dc4b`, delegated scope. `cargo test --locked --offline -p bay-cli --test adapter -- pinned_resources emergency_batch sweep_stops cancellation_and_timeout` passed four cases. CLI and pinned readers saw the active batch cgroup epoch, rejected stale requests and survived dropped readers. `python3 -IB scripts/rust-resources.py --bay target/debug/bay` exercised normal completion with a partial observer, then paused only a disposable controller and queued observation and emergency stop before its child exited. Stop won without a checkpoint; both runs released the cgroup and observation socket. No VM or per-agent attribution.

**W4c/W5 · Recovery view · Partial.** Linux debug `d4210a286f096918c014dfc652b554876c0fb38da8fa1655d7b2c368786e1802`. `cargo test --locked --offline -p bay-cli --test draft -- verified_export live_backup damaged_rolling policy_audit_distinguishes` passed four cases. Recorded full Process Live/Draft exports, refused incremental and VM receipt requests, verified the digest independently and excluded the source receipt from a fork. Removing an archive and saving newer files did not advance the historical receipt. A failed receipt write left a verifiable archive. `python3 -IB scripts/rust-resources.py --bay target/debug/bay` under delegation exercised both consoles and refused stale readings across rename and Trash, then restored the disposable workspace. No worker census or independent recovery claim.

**W4c · Broker counters · Partial.** Linux Process host `25c74fc911785159f37f999ff5a2c3ad8012f784098625e5a5497be2b0ec59dd`. Run `scripts/rust-resources.py --bay target/debug/bay` in a delegated scope, plus `cargo test --locked --offline -p bay-broker --test broker`. Actual guest socket byte counts matched two rejected HTTP exchanges. In two cold runs the plain and interactive PTYs showed the same run identity as the resource sample. An off-network workspace had no broker reading. Stop and reopen did not carry counters forward. This does not count upstream traffic or qualify VM metrics.

**R1 · Paused transfer acknowledgment · Partial.** Run `python3 -IB scripts/rust-settings-crash.py --transfer --bay target/debug/bay --sha256 "$expected"` with Python-enabled GDB on Linux x86-64. Debug host `37a959cb0c2e9a78b4b45396abb764008501e65b5f0c99a0b9d5329d0298815c` refused to acknowledge a second chunk after an earlier byte changed, the key changed, the journal, manifest or payload was replaced, the output appeared, its parent was redirected or a cancellation marker appeared. The drill restored the original inputs or explicitly repaired the damaged prefix, then compared each published copy byte for byte. Local encrypted copy only, not a writer handoff or a power-loss test.

**W5 · Rotation interruption drill · Partial.** Linux x86-64 debug host `74bf8032f9539c1a30d006a06ccfc4e17d9a0c00927a034b5bbd900769979b4a`. Run `python3 -IB scripts/rust-settings-crash.py --rotation --bay target/debug/bay --sha256 "$expected"` with Python-enabled GDB. The drill killed only the disposable host after publishing the review cursor, pending witness, replacement and committed witness in separate runs. Moving the previous backup during staging caused a refusal before replacement. All five cases rejected stale approval, left one local key after recovery, removed the synthetic source registry, then imported both generations from a fresh offline fork with separate backups. Swapped keys failed authentication. The draft tests also cover empty, partial, complete and unrelated staging data. This tests process death on one machine, not loss of power, media or a separate device.

**W4/W5 · Partial · Linux x86-64 `51df72a801` and `182e73f2d0`.** Run `cargo test --offline --locked -p bay-entry --lib` and `cargo test --offline --locked -p bay-cli --test groups --test adapter -- group_check cold_group_and_adapter`. Fresh OMP checks refused non-directory, read-only and missing-under-read-only session and marker destinations; an existing writable bucket under a read-only root passed without creating a journal. These are cold prerequisites, not actual harness launches.

For [managed conversation rotation](reference/rust.md#save-and-bring-back-work), run `cargo test --offline --locked -p bay-cli --test draft -- managed_key_ managed_session_ encrypted_conversation_is_separate` and `cargo test --offline --locked -p bay-cli --bin bay -- sealed::keys sealed::automatic`. Disposable registries covered small and framed Pi snapshots, mixed generations, stale and swapped inputs, ancestry, immediate key loss and reconstructed interruption states on both sides of replacement. Old ciphertext stayed readable with its original key. This does not establish power-loss durability or revoke old copies.

**W3 · Partial · boolean sealed operation.** Linux debug host `c55ade1bb4c1f3be449633d52723532ba288ad8430f32dcd22e40e2cb5cac989`. Run the native age tests below and `cargo test -p bay-cli --locked --bin bay -- sealed::`. Seven integration and six unit cases passed. Valid, missing, wrong-type and extra-field records produced single booleans. Changed input and verification tokens could not authorize validation. A held writer consumed an incomplete intent; after seven completed attempts the next preview was refused. The tests checked redaction, duplicate keys, unsupported rules, negative zero and integer bounds. No guest route or arbitrary schema engine is qualified.

**W3 · Partial · restored sealed inputs.** Linux debug host `ab38c9de9bd1d80af387e5b90aa06dae6d4c9a0eb089961a514aa8820f5fc58b`. The native age command below now covers two disposable registries on one machine. Both an ordinary signed kit and a signed review over 1 MiB restored and verified with the original source UUID and independently checked ciphertext digest. A review for one recovered Draft failed on another. Missing pins, wrong source, wrong slot, damaged ciphertext and replay failed. Neither Draft acquired a sealed revision. The clean-host `configuration_kit` test also passed. This is not a physical host transfer.

**W3 · Partial · local sealed recovery proof.** Linux debug host `02fcef8d74cb2c4c33a5bff261f038a72711ba431eb4343204709e9a0df6cbdc`. Run `BAY_TEST_AGE_DIR=/trusted/bin cargo test -p bay-cli --locked --test sealed -- --include-ignored` with native age and age-keygen, plus `cargo test -p bay-cli --locked --bin bay -- sealed::verify`. Six integration cases and one binding/padding case passed. A fresh hybrid identity authenticated local-only and export-withdrawn revisions without authorizing export. Watches saw no identity read during preview, blocked custody, stale confirmation or replay. Wrong keys, additional plugin lines, concurrent writers and altered inner records failed. This does not qualify user-program access or a guest reader. [Host workflow](reference/rust.md#keep-an-encrypted-input-outside-the-workspace).

**W3/W7 · Partial · Linux Process launch dependencies.** Debug host `1381ed1bc9a47d38381ceb70f26c219106463af3ff607032119cf06a9b43e726`. Repeat the [Restricted drill](../scripts/rust-restricted.py) below. A missing operation, incomplete grant set and same-name wrong operation blocked a batch writer. After Start, withdrawing and regranting both routes still blocked the first PTY on the old supervisor; a fresh run succeeded. Explicit Off, Live and OCI enrollment, conversion to Live and Process-to-Container migration cleared inherited requirements. The settings kit inventoried required names and restored an offline shell. `cargo test --offline --locked -p bay-cli --test adapter -- cold_group` matched CLI and typed readiness before approval, with the wrong operation, with the right one and after withdrawal. An offline Trial created from a disposable Draft with the frozen `7464a8d7b4` kit executed `cp input output` and imported the result under the new host. This tests local approval and launch, not upstream availability.

**W3 · Partial · Linux x86-64 Process Restricted.** Debug host `73e95c102eee7f6c684022762d095bbd5b50c38aad31264aea21e0db8fcb063a`. Run `python3 -IB scripts/rust-restricted.py --bay target/debug/bay` in a delegated scope. A reusable profile selected Restricted; a real Process fetched a Git checkout, downloaded a digest-pinned package and posted to the exact reviewed model endpoint. The local witness saw no bearer, direct connection, redirect target or wrong-model request. Valid synthetic credential, account, push and WIP previews accepted under Balanced were denied under Restricted. A current-binding policy carrying a forbidden push withheld **all** its routes. The signed settings kit recorded Restricted and restored offline. Temporary servers, secrets and registries were disposable. This checks broker permissions, not model quality, general public access or a real provider. [Operator instructions](reference/rust.md#omp-and-network-access).

**W6 · Partial · Linux x86-64 Process Git recovery.** Debug host SHA-256 `b4c67b3ac011c288bc4a6cd681fd3f2463641eccfbc3c180243202470e6ccb4e`. In a disposable delegated scope with Python-enabled GDB, run:

```sh
python3 -IB scripts/rust-wip.py --bay target/debug/bay --cuts
python3 -IB scripts/rust-wip-publish.py --bay target/debug/bay
cargo test --offline --locked -p bay-broker --test broker
```

SHA-1 Draft and SHA-256 Live bundles recovered independently; active and stopped captures, changed runs, constrained space and damaged shelves were exercised. Real loopback `git http-backend` accepted both object formats. The operator tests refused stale plans, occupied refs, migration, malformed acknowledgements, missing scheduled baselines and changed credential pins. A reply lost **after creation** left an unconfirmed receipt and no replay. Delayed acknowledgement started a fresh cooldown. A replacement policy invalidated the old timer. All 16 broker cases passed. Fixtures remove their private Git servers, registries and temporary account data. No external Git provider, real account, production ACL, timer installation or cross-machine recovery is qualified here. Next: operator-side private HTTPS interoperability. See [scope and recovery](reference/rust.md#recover-work-in-progress-as-git).

**W4d · Partial · Linux launcher adapters.** On isolated servers, [tmux 3.8](../scripts/rust-tmux.py) at `64eef87ba1`, [Herdr 0.9.5](../scripts/rust-herdr.py) at `9bf7b7da5a` and [Zellij 0.46.1](../scripts/rust-zellij.py) at `b63ad1478f` exercised launch, focus, cancellation, detach, duplicate labels, stale registration and server replacement. Run each script with `--bay target/debug/bay` and `--tmux`, `--herdr` or `--zellij` pointing at that trusted executable in a delegated scope; use Python with `pyte` for Herdr and Zellij. These tests own and clean up their private servers. Herdr and Zellij do not guarantee atomic layout selection; keep the server private and avoid simultaneous layout changes. Gentrix is not qualified by these tests.

**Configuration-only recreation (W1/R1).** Development host `06a00553`, disposable Linux registries. [Operator instructions](reference/rust.md#recreate-settings-without-copying-a-project). After removing the source registry and signing key, a new registry with conflicting defaults restored pinned profile bytes and standalone tool digests, a fresh empty Beginning, shell and network off. Private edits, the project, login canary and broker grants did not follow. Reconciled historical decisions remained inert. Independently signed invalid trigger, provider, Full VM entry, lifecycle, budget and five malformed history variants were refused. Recipient decryption with native age 1.4.0 verified one selected portable ciphertext; local-only and withdrawn exports were refused. No second physical host or provider matrix implied.

```sh
cargo test --offline --locked -p bay-transfer --lib settings::
cargo test --offline --locked -p bay-profiles --lib
cargo test --offline --locked -p bay-cli --test draft -- configuration_kit policy_audit recipe_bundle profile_head
BAY_TEST_AGE_DIR="$trusted_age_bin" cargo test --offline --locked -p bay-cli --test sealed -- --ignored native_age
```

With delegated cgroups and Python-enabled GDB, run `python3 -IB scripts/rust-settings-crash.py --bay target/debug/bay --sha256 "$debug_sha256"` against the matching development build. Four additional process cuts covered export consumption, archive publication, inert record staging and workspace publication. The interrupted published archive itself restored into an offline shell. Interrupted registration required reviewed backfill; renaming did not revive approval. Use the **matching source revision** for each older candidate's scripts, not this expanded drill.

**Managed-file repair (W2).** Debug host `04750116` refused a damaged cold start, restored the approved `.vimrc`, refused repair during activity and exposed only the approved file to an offline Process shell. An encrypted export/import omitted both the synthetic private edit to `.config/gh/hosts.yml` and the host recovery file. Repeated deletion and identical edits rejected used approvals. `scripts/rust-settings-crash.py` interrupted repair after revision publication, recovery copy publication and target replacement. In all three cases the edit survived, the approved file was recoverable and checkpoint history did not change. These are local process cuts, not power-loss evidence or D6 model results.

## Daily agent readiness

**Operator handoff · Hold.** The short IDs below are prefixes of
the **extracted executable's SHA-256**, not source revisions. Follow
the link for full pins and limitations. Never combine results across
builds to qualify one kit.

| Which host? | What to do |
|---|---|
| [`7ccd271596e0` · local offline evidence](#d0d4--extracted-offline-baseline--partial) | Read the D0–D4 baseline and supplemental recovery checks. The route `--runtime` control was refused before launch. Do not retry it here. Separate registries and a diskless guest are not independent custody. This was not a full package qualification. |
| [`39787049` · D5 disk probe only](#d5--one-shot-quiet-host-disk-procedure) | Only on a **different quiet host** with a dedicated persistent case-sensitive Btrfs lab, independently checked pins and the specified guard. One fresh fixture, one confirmation. Preserve failures; never replay the two historical timeouts. Even success does not qualify arbitrary host edits or release D6. |
| **Fresh successor · no approved digest** | Neither host above, frozen `73996b78` nor a historical kit is the next D6 candidate. Keep the separate R3 guest cuts on hold. Follow the gates below in order. |

1. **Before booking an independent run**, build a clean locked package
   from one reviewed revision. Verify the archive, host and guest
   [against trusted pins](reference/rust.md#build-a-private-preview-kit).
   Pass [D0–D5](#why-the-pilot-needs-a-successor) and the applicable
   [successor regressions](#successor-regression-scope-after-39787049)
   on that extraction. A refused or unknown result remains open.
2. **Before launching controls**, follow the
   [independent operator sequence](#independent-operator-sequence):
   verify the build and release signature before distribution, restore
   without the source using separately delivered keys and rehearse
   rollback. Require a quiet host with [isolated fixtures](planning/daily-agent.md#qualification-boundary)
   and explicit approval of the new kit, runners, fixture hashes and
   resource limits. Keep approved digests separately.
3. **Only after the hold is lifted**, collect the
   [six controls](#fresh-six-control-run) in one fresh attempt. Stop on
   refusal or failure and retain the ledger. Do not fill gaps from
   another run. Review workload costs, transport, model correctness and
   recovery separately. A comparable run is not pilot approval.

### D6 · Quiet-host handoff · evaluation only

**Hold the independent run. No personal pilot.** `2673bf59` is historical
only. Its results do not apply to a successor. Do not spend an independent
host window until a fresh extraction passes the local safety and recovery
checks. Do not retry model controls on the original host.

#### Successor regression scope after `39787049`

**Not a release result.** Both `73996b78` and `39787049` predate the
following changes. Retain their receipts as historical evidence only
for these paths. A clean successor needs one source revision, locked
inputs, a newly verified extraction, runner and fixture pins, and new
approval. Use the **extracted executable** on the same disposable
fixtures for each applicable black-box check. Record source-only unit
tests and debug fault injection separately. Neither substitutes for
the extracted executable, an independent host, or any of the six D
controls. Keep the D5 disk, R3 guest and D6 model holds in force.

**Basic Process Draft and OMP gates**

- **D0/D1 · Folder selection.** Require `9bd0394`, `b6bc4b8` and
  `9e6ed4b` in the successor source. In two Drafts
  bound to one folder, set, clear and reset the same choice. Reject
  both previous confirmations. Replace the folder during Set and Clear;
  require the previous choice to survive and a fresh preview to succeed.
  Repeat with two Settings signers, a changed sibling and a transfer
  hold. Remove the last nested shortcut and check `bay default --show`
  and both consoles against the actual ancestor choice. Test stale and
  unreadable dormant records separately. Verify actual bare Open and
  explicit UUID Open; a default must never disambiguate Stop or Apply.
  For the extracted host use the [guarded entry](reference/rust.md#guarded-development-rehearsals)
  `python3 -IB scripts/rust_rehearsal.py folder-open --bay "$bay"` in
  its own scope. Run folder-choice, signed-default and workspace
  rehearsals separately.
  Keep four cold preference outcomes in the new receipt:
  1. Bare `bay`, change the default while waiting, choose Later. Refuse.
  2. `bay open`, review settings, switch the default before Adopt. Refuse.
     For both refusals verify both Bays stayed stopped and the selected
     settings lock is byte-for-byte unchanged.
  3. Keep the default stable, review and adopt. Verify the selected
     generation advances and the expected Draft opens.
  4. Use `bay open --id UUID`, change the default, choose Later. Read
     the original UUID's private marker, not the new folder choice.
  Record the extracted executable and fixture digests separately from
  the local debug PTYs. Those PTYs cannot satisfy this checklist.
  Include the signed-launch selection changes in the successor. Use
  disposable OpenSSL keys for the same script's moved-folder Start
  checks. Require the batch to leave no marker on refusal, then verify
  positive batch, explicit UUID and ambiguous-parent override controls.

  Include `f1beff4` in the successor source. Record these separately:

  - **Detection control (source only).** In
    `selection_rejects_new_members_and_lost_markers_without_another_lease`,
    remove a registration marker during lookup without removing the
    workspace. The timestamp-only implementation missed the removal
    when the directory stamp stayed unchanged. The new comparison of
    the actual names refused it. The test does not force a timestamp
    collision on every filesystem. This changed detection, not which
    Bay won: no wrong workspace was observed opening.
  - **Selection and recovery (extracted host).** Bind an ancestor and a
    nested Draft. Record both UUIDs. From the nested folder, verify
    implicit `bay plan` returns the nested UUID. Move the nested workspace
    aside in the disposable fixture, leaving its marker intact. Implicit
    Plan must refuse, not return the ancestor. `bay plan --id` with the
    ancestor UUID must still identify the ancestor. Restore the nested
    workspace and verify implicit Plan returns its original UUID. Record
    actual Open separately under the guarded launch checks above.
  - **Distinct overlap control.** `99426a7` used real directory identities
    with synthetic alternate paths to check visible ancestor matches.
    That is not a bind-mount trial, evidence about hidden ancestors or
    proof of exclusive writer ownership. Keep real mount evidence separate.
- **D0/D2 · New approvals and rollback boundaries.** For the successor,
  use separate disposable registries. Never let an older controller
  write the newer registry. Keep older media and their original pins;
  an expired preview is not evidence of an unreadable backup.
  1. **Enroll (`cd31aae`, `68a641b`).** Review an ordinary text file with
     no recognizable secret name and a separate ignored `.ENV.Test` with
     synthetic text. Require the general warning in both cases, a name
     hint for the second, and no file contents. Check a separate `CLAUDE.md`
     and `.agent/SKILL.md` fixture for path-only startup warnings. Discard
     earlier enrollment previews, including v8. Take a fresh v9 review
     with a registration directory already present. Replace just that
     directory in a stopped fixture, keeping the original intact.
     Confirmation must refuse without publishing. Restore it, preview
     again and confirm. Repeat the competing first-use check separately
     under guarded admission, including the single winning UUID.
  2. **Tracked inputs (`b803eff`, `cfcb2f9`, `914b144`).** On a disposable
     legacy fixture, check `bay profile tracking --channel editor` before
     reading any host source. Expect `legacy` for the old binding.
     Untrack and approve Track anew; require `bound`. Keep the source
     absent while inspecting the grant: it should still be `bound`, not
     a claim of available content. Remove the channel head in this
     fixture only. Require `unavailable`, then a fresh Untrack review and
     successful withdrawal. Check `untracked`. New local channels and
     upgraded heads are not backwards readable. Fixed pins and signed
     profiles need separate positive checks.
  3. **Offline recovery (`b3ae8be`, `d606265`).** Use new previews for
     single Fork, Kit Restore and whole-group Fork. Change only the
     selected registration parent for the first two, or occupy the new
     directory name for the third. Require refusal with no recovered
     UUID and no overwrite. Separately pause a group **preview** after
     staging begins and before its final destination check. Create the
     destination with a synthetic canary. Resume; require a failed
     preview, no plan ID, unchanged canary and no published registry.
     Record an unobserved timing window as untested, not as a pass.
     Restore the fixture, preview again, then
     compare the resulting files, mappings and inert settings against
     independent expectations with the source unavailable. Do not
     substitute local debug tests for the independent recovery drill.
- **D3/D4 · Cold grants and pending reviews (`4ffc4c2`, `97a7339`).**
  Use a new disposable Process Draft and synthetic endpoints only.
  Follow [cold grant lifetimes](reference/rust.md#omp-and-network-access) and
  review these independently of the active-stream check below:
  1. Preview twice on one boot with unchanged policy. Require the same
     plan ID and no boot identifier in the review. Approve on that boot;
     check that adding another grant and reopening preserve the first
     cutoff. Confirm expiry denies access on **two** cold opens.
     Approve a replacement, revoke it by name and reopen: deny again.
     Only a fresh reviewed grant may restore eligibility.
  2. Keep one unapplied confirmation and an approved grant with time
     remaining. On a separately authorized reboot, confirm the prior
     plan must fail before creating or advancing the policy head. A
     signed prior review is not reusable. The saved grant is withheld
     (`grant_clock`), not eligible merely because its Unix expiry is
     future. Revoke by name, preview and approve anew. Also test a
     legacy policy with no elapsed budget: honor the original Unix
     expiry only, including refusal after expiry; never treat a
     different boot identity as a missing budget.
  3. Compare policy inventory, cold admission, group readiness and
     dashboard advice for the same required route. Recheck after the
     last member. No combining one model's elapsed window with another's
     Unix deadline. Saved Unix expiry counts are not live eligibility.
  The [local simulations](#boot-bound-grant-evidence) are not proof of
  an actual reboot, suspend, signed cross-boot rejection or model use.
- **D3/D4 · Active service expiry (`50915c1`, `7e7ec28`).** Use a synthetic model
  listener and the reviewed Process route. Check cold admission, warm
  reconnect, a near-expiry minimum window, rotation and withdrawal
  during streaming. Backpressure an upstream write across expiry;
  verify no new application bytes enter the socket after expiry,
  including buffered TLS writes. Distinguish bytes already queued in
  the OS. Test each deadline independently: elapsed time exhausted
  while Unix time still permits the request, and a forward correction
  past Unix expiry while elapsed budget remains. Include an unexpired
  control that resumes after draining. Cover suspend and rollback
  only in an independently authorized clock lab, never by changing
  the operator machine's clock. Confirm the journal outcome and no
  automatic resend. The unnamed socket unit checks write and flush
  decisions, not physical suspend or a real provider.
- **D6 · Cost controls (`88e09bc`).** Use the [candidate-bound runner](#candidate-bound-supplemental-costs)
  rather than invoking the measurement scripts directly. Review and
  measure each case separately. The review now includes the admission
  helper; never reuse an older plan ID. Missing or invalid full-stall
  readings invalidate the report even after the workload finishes.
  Costs remain separate from the six controls.

**Conditional setup and optional recovery**

- **D2/W5 · Opt-in checkpoint timers (`55447a9`).** Keep the default
  timer off in the basic pilot. For timer qualification, check that
  unchanged files and session coverage preserve the checkpoint ID
  and rolling order across both unchanged and switched storage layouts.
  Run the source-only late-edit test below separately. On the extraction
  verify a changed file produces a new recoverable point, a failed
  save remains visible, and a later successful save clears the timer
  warning. A timer must not promote the protected point or Apply edits.
- **W4c · Resource observations (`7c17640`).** Distinguish stale
  historical values from new rates. Verify a fresh baseline after
  restart and after a sampling gap of at least two seconds, including
  a gap of that length caused by suspend. Check two open viewers and
  reclamation separately; a sample reset is not evidence of reclaimed RAM.
- **D2 · Folderless Git setup (`ea48534`, `7cdea47`).** Required before
  using clone-based setup; not evidence against a manually seeded
  offline Draft. Use the [guarded entry](reference/rust.md#guarded-development-rehearsals)
  `python3 -IB scripts/rust_rehearsal.py clone --bay "$bay"` in the
  specified scope on the extraction for both Git formats. The pinned
  direct script is unguarded. Interrupt checkout, withdraw fetch
  permission, recover abandoned staging and verify no partial install
  or second fetch. Block and close the receipt pipe; verify the installed
  HEAD offline, released locks and cold Stop. Use `--interrupt` only on
  a matching debug build for the GDB cut. Run the normal sensitive
  control and separately add `--casefold "$lab"` to the guarded command
  on a dedicated short-path lab directory supporting `chattr +F` on
  new empty directories. Only the disposable registry's trial staging
  gets the flag. Require inherited folding, refusal of colliding case
  and Unicode normalization pairs, and empty-subtree refusal. Ordinary
  nested names and links must still install. A prerequisite refusal or
  the shared-stage `rust-wip.py --casefold` drill is not a pass.
- **W6 · Optional WIP.** Check withdrawal before acknowledgement,
  unconfirmed reservation and no replay with the [guarded entry](reference/rust.md#guarded-development-rehearsals)
  `python3 -IB scripts/rust_rehearsal.py wip-publish --bay "$bay"`.
  Separately add `--pressure` for a 120-second loopback stall on the
  extraction. The normal runner's short delays do not exercise that
  timeout. For `7e7ec28`, separately check an account cutoff reached
  with time left in that window, and an account without a cutoff.
  The ordinary pressure drill does not prove either clock correction.
  Check conflicting receipts and bounded fallback with
  `python3 -IB scripts/rust-wip.py --bay "$bay"`. Use a fresh scope
  for each drill. A verified bundle is not remote
  custody. Neither workflow is needed for ordinary local checkpoints.
- **R1/X3 · Optional group recovery (`54e05c2`, `515c96f`).** Substitute
  a member directory during review and comparison; reject the changed
  selection. Hold stdout full during fork preview and publication,
  verify plaintext staging is gone, then recover the exact mapping
  after losing the reply. On a disposable Linux x86-64 account with
  Python-enabled GDB and visible wait channels, use the guarded command
  below. Set `host` from an independent SHA-256 pin, not from `$bay`.
  This is not a group move or a substitute for the basic independent
  single-Draft restore.

```sh
systemd-run --user --scope --quiet -p Delegate=yes -p MemoryMax=10G \
  -p MemorySwapMax=0 -p TasksMax=2048 \
  python3 -IB scripts/rust-group-recovery.py --bay "$bay" --sha256 "$host"
```

**Source checks only.** On the reviewed successor checkout, run these
isolated cases before spending a host window. No live Bay, provider or
clock change is required. Record the revision separately from the host
digest. The optional X4 lab (`d146d88`, `b7f4435`) has separate
[placement controls](#additional-local-controls); do not include its
results in a daily decision.

```sh
(
  umask 077
  cargo test --locked --offline -p bay-history --lib -- \
    unchanged_timer_refuses_a_late_edit_without_a_watch_event &&
  cargo test --locked --offline -p bay-broker --lib -- \
    publication_cannot_resume_a_pending_socket_write_after_expiry &&
  cargo test --locked --offline -p bay-cli --bin bay -- \
    reused_reading_cannot_keep_rates_from_an_unrelated_interval &&
  python3 -IB tests/e2e/test_herdr_guard.py -k cost_refusal
)
```

#### Local successor · `73996b78` · independent run blocked

**D5 restriction · arbitrary-name personal exchanges blocked.** Use this
frozen kit only with the controlled, unambiguous fixtures. Manually
avoiding confusing names is not an enforceable control for agent-created
files. The frozen source checks descriptor path spelling and exact-path
preimages and uses no-replace creation for Add and Keep both. It does
not check neighboring names for canonical caseless collisions or qualify
replacement, Merge and deletion on case-insensitive volumes.
No unintended replacement has been demonstrated;
do not authorize that path for a pilot. `4240d88` adds creation and
rollback checks to development, not to this artifact.

Before lifting this restriction, test the **same freshly extracted
successor** on case-sensitive and case-insensitive directories. Put
`Parser.rs` in the destination and `parser.rs` in the source. Require
Apply and Absorb to refuse replacement, Merge and deletion through the
other spelling, with neither bytes nor history changed. Repeat with a
case-only rename between review and confirmation, `ß`/`SS`, composed
and decomposed names, saved sources, conflicting Keep both siblings,
multi-file review and interrupted Undo. Verify a distinct exact-spelling
transfer and recovery work. Missing filesystem coverage remains a hold.
These checks do not replace independent qualification or permit a D6 retry.

Linux `7.3.8-1-cachyos` x86-64, Rust 1.85.1, source
`de3b194b501063aa8c75d4b4be5a40f8f6005096`. Clean source archive,
empty host and guest targets, pre-fetched locked inputs.
`CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=5 make rust-package` passed
including workspace PTYs. Ran the [kit verifier](reference/rust.md#build-a-private-preview-kit)
first without output and then into a new private directory. All three
digests matched. These are **locally derived pins**, not an independent
rebuild, trusted signature, input approval or permission to launch.

| Local input | SHA-256 |
|---|---|
| Kit archive | `334b11de7c0e9280dc62684c0789abd6783207ecb7bc016d095744c31e283d4c` |
| Extracted host | `73996b78cd16693c14ff579d55279c9e9b94b5394e4a967552db9d5bc62aeda1` |
| Shell image | `1bddbd133a93011190987d4cd3e8d79a5eb6de5699e03e968a660e8e66a9c56e` |
| OMP fixture | `91383cac9bee60ff5c4c8434a4121766828c4b1e2639c5ef4e0a85637c6a725a` |
| Runner source set, in `SOURCES` order | `7ce5ac7e7724083bb6a8ca613e0b52f385fc6d2aca34999a9da0bb8c52ab02a0` |
| Attempt coordinator | `e2b4781444ce0718427a55caa937222cd5dceec834e83aeffb282f006545a945` |
| Evidence checker | `5ebf298f75f13e3dccd2e12355acb48f51b9f68e44ebad1c74f2cb5c40e3f2dd` |

No prior receipt transfers to this build. Do not reuse an older manifest.

**Same-host reproduction only.** A second source extraction with empty
targets produced byte-identical archive, host and image. The verifier
accepted a disposable test signature with the three expected pins.
It refused a wrong namespace, wrong principal, each incorrect digest,
writable signer policy and occupied extraction path. The rollback drill
also passed on that second extraction. The two builds shared a machine,
toolchain and dependency inputs. The test signer is not a release signer.

**Local regressions · Partial.** These checks used the first extraction,
disposable data and the source above. Run as an unprivileged operator
with a delegated scope. Pass `--bay "$KIT/bay"` to the named scripts.
These checks use no inference server or real accounts.

- **D0/D1:** [rust-review.py](../scripts/rust-review.py) with the host
  pin, pinned OMP, clean source as `--card` and a fresh private `--out`
  passed the unchanged guard. Competing initialization had one winner;
  invalid lock, missing store/tool and unavailable user namespace refused.
  Two concurrent Drafts and a nested offline OMP extension kept separate
  writes. Scope anonymous memory went from 34,824,192 bytes before the
  shells to 244,240,384 during concurrent work and 38,313,984 after
  release. Cleanup completed. This is not model capacity.
- **D2:** controller loss preserved private edits and notes, unchanged
  history and original; four extractions passed. `rust-storage.py`
  exercised reserve refusals and ENOSPC during backup, journal, lock and
  receipt writes. Run `rust-settings-crash.py --sha256 "$host" --recovery`
  for first-key staging, sync failures, recovery and export cuts.
  A separate Draft Restore took the root from 0750 to saved 0755;
  Undo restored 0750 and newer bytes. Workspace and history stayed 0700.
  With GDB interrupting immediately after a successful `fsync`, move the
  backup parent and install an unrelated file at the requested name.
  The staging-file cut refused publication. The directory cut reported
  uncertain publication; the displaced archive imported inertly. Neither
  touched the replacement.
- **D3:** `rust-settings-crash.py --sha256 "$host" --broker`,
  `rust-routes.py` and `rust-clone.py` passed journal interruption,
  expiry, withheld credentials, stale grants, SHA-1/SHA-256 checkout
  and abandoned socket cleanup. Loopback fixtures only.
- **D4:** `rust-entry-exit.py`, `rust-console.py --stop-review` and
  `rust-stalled.py` passed pasted detach, stale Stop and 15 stalled
  viewers plus a writer. `rust-herdr.py --herdr "$herdr" --omp "$OMP"
  --omp-resume` with private Herdr `14d9e8bc8b4a…` kept editable unsent
  input after tab loss, omitted it from journals and recovered the older
  selection through cold reentry and two encrypted Stops.
- **D5:** `rust-approvals.py` rejected queued launch, Apply, Absorb, Undo
  and Reset answers; fresh transfers and Reset passed. `rust-exchange-crash.py
  --syscall` passed six forward, six Undo and four recovery interruption
  cases and ten stale refusals.

**D3/D4 scope decision — optional readiness only.** Frozen `de3b194`
already checks required routes against broker admission at launch and
reads run-local metadata with workspace, configuration, epoch and
freshness checks (`runtime::routes::Reading::read`). `178812b` adds a
silent comparison to an operator-supplied run UUID; `3139554` exposes
only required and unavailable counts plus identity and sample time on
a separately negotiated observer pipe. Neither changes grant admission,
credential handling, request authorization, revocation, terminal start
or reattachment. A passing observation cannot authorize a later action.
Neither addition requires replacing the frozen candidate.

**Separate mainline evidence, not a frozen pass:** the disposable
[runtime drill](../scripts/rust-routes.py) (`--runtime`) exercised
rotation, revocation and reapproval without restarting, stale epoch
refusal after restart, no credential content reads during observation,
and rejection of general actions on the observer pipe. The frozen D3/D4
evidence remains the local checks above; no control was rerun for this
classification. Keep independent qualification on hold and the resource
guard unchanged. Do not substitute a newer host or runner.

**Extracted-host CLI assertions.** Compile the [Draft integration
fixture](../crates/bay-cli/tests/draft.rs) with `CARGO_BIN_EXE_bay`
set at rustc invocation to the absolute extracted executable. Run each
matching test separately and require an `IN_OPEN` event on that executable
for each, comparing the executable hash before and after the set. All
25 passed, including failed emergency output, lost withdrawal and Apply
replies, stale paired Reset, both versions of the orphan-note collision
(before and after approval), sibling branch recovery and fork replay.
The unique test prefixes were:

```text
initialization_refuses_linked enrollment_confirmation_rejects emergency_withdrawal
emergency_never_unlinks emergency_retires_only note_free_restore mixed_harness_verification
managed_session_round_trip managed_key_rotation_resumes reviewed_route_withdrawal
account_grants_bind credential_review policy_audit_distinguishes grant_reports_commit
native_resume_failures resetting_paired_history lost_apply_receipt apply_protects_files
partial_apply_allows saved_apply_stages protection_moves_without fork_approval_cannot
verified_export_records compare_export_checks extraction_publishes_only
```

**BAY-18/19/23 · Partial.** Use the same per-test executable mapping and
open checks for [parallel_readers](../crates/bay-cli/tests/parallel_readers.rs)
and [shared_exchange](../crates/bay-cli/tests/shared_exchange.rs).
Five plus eight further cases passed on the first extraction.

- Amber and Birch shared an original; Cobalt used another. Under one
  registry reader, three synchronized full checks verified two points
  and one encrypted session each. Three synchronized Pi-format imports
  returned distinct identities from their source selections, preserving
  each selected journal and its bytes. Replay and repeat preview reported
  the occupied ID without another import. Registry and workspace
  contention remained distinguishable from integrity failure.
- A separate three-way Apply race committed one shared edit and the
  independent edit. The other shared writer got busy or stale with no
  receipt. Undo restored both originals. The separate shared-destination
  exclusion test checked all three private edits **after both Undos**.
  Other controls covered overlapping roots, unrelated siblings, missing
  evidence, protection failure and lost replies. These are synthetic
  stopped-workspace cases, not three active agents.

**D5 · Cross-filesystem Git · Partial.** The following stopped Process
Draft drill passed twice on the first extraction: original on tmpfs with
registry on Btrfs, then the reverse. Require different `st_dev` values.
Give child processes only a fresh private `HOME`, a disposable absolute
`BAY_HOME`, `PATH=/usr/bin:/bin`, `LC_ALL=C`, `GIT_CONFIG_NOSYSTEM=1`
and `GIT_CONFIG_GLOBAL=/dev/null`. Use `git init --template=`. In isolated
Python put the frozen source's `scripts` and `tests/e2e` on `sys.path`
before importing `rust_routes.inventory(root, ('.',))` for each tree. Compare all
relative paths, types, modes, file hashes and link targets, including
`.git/index`. This does not compare ownership or timestamps.

1. Commit three regular files with `base`, stage `staged`, then write
   `unstaged` without adding. Include an ignored file and an untracked
   file. Enroll with `--allow-exchange --quiesced` and compare both trees.
2. Give the third file distinct host and Draft edits. Each direction's
   single-path preview must report a conflict, zero writes, no plan ID
   and unchanged inventories.
3. For Apply use the first file in the Draft; for Absorb use the second
   in the original. Set the incoming mode to 0755, edit, preview, then
   replace the incoming contents with binary data containing NUL.
   Confirmation must refuse as stale without touching either tree.
4. Preview again, confirm the new ID and compare both full inventories.
   Only the selected destination file may change, matching the reviewed
   bytes and mode. Repeat that committed ID in the fixture and require
   `already_committed` with no additional change. Review and confirm Undo.
   Both inventories must equal their pre-transfer values, including
   unrelated divergence. Verify `git show :PATH` still returns `staged`
   and finish with `bay checkpoint verify --all`.

**BAY-12/24 · Partial.** `rust-palette.py --bay "$KIT/bay"` with
`BAY_TEST_AGE_DIR` pointing to the fixture tools passed. The console
exercised marked changes, conflict, deletion, review drift, cancellation,
Undo and a 60×12 exchange receipt. Recovery checked `1 receipt` and
`2 receipts`. The same run covered the offline import picker, trash,
sealed input selection, Trial and managed repair. No provider or
independent operator was involved.

**W4 · Private terminal clients · Partial.** Same first extraction on
Linux, no inference. Pi `f399e8d4…` passed `rust-workspaces.py --pi-only`
and `rust-herdr.py --pi-first-use` with the pinned binaries. The latter
dismissed the real welcome screen, recovered editable input after forced
tab loss, checked cold reentry and both encrypted Stop identities.
`rust-zellij.py` with `3e7a1c3f…` passed duplicate labels, cancellation,
focus, detach, rename and restart without connecting to the sibling test socket.

`rust-tmux.py --strip` initially **failed** after window loss. The pane
contained both correct replies, but the test's pyte client ignored
`CSI 2S` (scroll two rows). Use the supplemental [test at a15a633](https://github.com/shahzadlone/bay/blob/a15a6330935cbac7ffb49d25f9f9ebaa9c718c1c/scripts/rust-tmux.py)
with tmux `f4d25f69…`. The normal launcher test and four paired runs at
122×32 Draft and 72×32 Live passed. Both widths exercised batched
scrolling. The client and pane independently showed the completed
pending line and next input exactly once in order, with the active mode
visible on the client. This changes neither the host nor the daily runner.

**Recovery and rollback · Partial.** [Rehearse an upgrade and rollback](reference/rust.md#rehearse-an-upgrade-and-rollback)
with historical `2673bf59` solely as the old version and `73996b78`
as the successor. Four disposable registry owners, no shared writer.
The old backup recovered in the successor and in a separate old
installation. Both verified the two inherited points and extracted the
distinct pinned tree. Neither inherited grants. Wrong key, substituted
archive, wrong archive pin, occupied name and host Apply were refused.
Newer work recovered inertly from a separate successor backup. Cleanup
passed. Using the archive hash as a host pin refused before receipt
creation. This is not in-place rollback or proof the old host can
read a new archive.

On the successor, verify the index checksum and run `checkpoint verify
--all` after each step: enroll a paired Draft (index 5), approve file
deduplication and save (6), save with a synthetic sealed reference (7),
Reset with that reference (8), then Reset without it (still 8).
The old reader's 1–4 and successor's 1–8 limits are source contracts,
not a tested matrix of all combinations.

[Cold handoff](reference/rust.md#rehearse-a-handoff-to-a-second-operator)
passed in separate processes on this **same** host and login. Remove
the synthetic source copies after copying media and keys separately.
The second process recovered the dirty Git index, private home, history,
pinned tree, synthetic Pi journal and historical note without changing
current work. Also passed with `--compare-import`. Wrong inventory pin,
altered point, truncated archive and extra file refused. These drills
are not independent-device evidence.

**Offline cost sample · Partial.** First extraction, Git 2.56.1 and
Rust 1.85.1. Run `rust-cost.py --bay "$KIT/bay" --scope-cpu --phases
varied --samples 3 --sysroot "$(rustc --print sysroot)"` alone in a
delegated scope. Guard passed. Wall and scope CPU times in milliseconds:

| Phase | Native wall | Draft wall | Native CPU | Draft CPU |
|---|---:|---:|---:|---:|
| Launch to shell, once | 2.08 | 40.97 | 2.27 | 32.03 |
| First edit, once | 63.42 | 55.96 | 52.89 | 56.51 |
| Warm edits, median | 31.48 | 32.09 | 31.43 | 32.05 |
| Warm edits, maximum | 32.06 | 32.45 | 31.68 | 32.66 |

Draft Stop after edits took 56.76 ms wall. Full verification medians
at two, four and eight retained points were 14.70, 15.33 and 15.23 ms.
Separately `rust-tool-cost.py --bay "$KIT/bay" --samples 3 --mib 1`
reported one shared object and median manual saves of 5.99 ms for a
mutable copy versus 3.23 and 3.14 ms for two Drafts sharing one tool
object. Upgrade,
rollback, Trial pin, prune and independent reinstall passed. The tiny
fixture does not measure prompt latency, isolate Git or compiler
overhead, or establish near-host performance on a real project.

**Still blocked:** independent provenance and trusted distribution,
independent restore, fresh approved fixture manifest, six guarded
controls, workload cost comparison, operator identity separation and
explicit review. No local evidence here authorizes a model run or pilot.

#### Why the pilot needs a successor

**Package gate failed · `9b2c3342e61f1fb0ec247ecd5e2177c1279f9054`.**
The initial guest cache lacked `diffy`. After fetching locked inputs,
a clean offline build reached the extracted-host PTY check but expected
the old Storage footer. A separate rehearsal also expected Quit on the
first help page. The revised checks use Esc to return from the Storage
editor and End to read the full help warning. The workspace rehearsal,
narrow Live and Draft receipt views and 19 daily-card tests passed.
This did not publish a kit. Changing the workspace test changes the
runner digest; use a new source revision, extraction and approval
manifest. No model run, independent evaluation or pilot is authorized.

Verify the following D0–D5 cases on one extraction. They are separate
from the six controls:

| Gate | Post-freeze changes to verify |
|---|---|
| D0/D1 · approval and teardown | Reject queued approvals. Finish emergency shutdown and withdrawal even if the report cannot be delivered. |
| D2 · recovery | Recover interrupted first-key publication, verify backup destination identity and preserve project permissions. A note left by an interrupted import must reserve its UUID even for a save with no note. Test both preview and confirmation, then compare imported bytes independently. |
| D3 · service use | Refuse stale access and distinguish committed withdrawal from lost output. Verify broker cleanup after supervisor loss. |
| D4 · attachment | Isolate pasted detach keys, stale prompts and stalled clients. Recheck cold entry, selected branches and encrypted recovery. |
| D5 · host edits | Reject stale Apply and Reset approvals, verify paired protection and Undo, and distinguish a committed change from a lost reply. |

The older import path checked journal identity but skipped recovered
notes when importing a note-free package. A leftover note could appear
to belong to the new conversation. This is a D2 blocker even without
network access. In contrast, `bay transfer` Begin exclusions and paged
repair are optional R1 work, not required for a direct copy of an
independent backup. The desktop inspectors, catalog history and placement
lab are also outside this pilot. No result here qualifies those paths.

#### Historical candidate · `2673bf59` · offline evaluation only

Earlier retirement: `15b65315` accepted the same fork confirmation twice after the first recovery was renamed. A disposable archive produced two distinct private workspaces. This did not overwrite the original or give the forks host access, but it duplicated recovered data without fresh review. The occupied-name refusal in the rollback drill did not detect it. Do not run the six controls on `15b65315` or `5836fd84`.


Linux x86-64, clean source `7464a8d7b4f5f75bd2dd9853f182b44e4fa184b0`, empty build targets, Rust 1.85.1. `CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=5 make rust-package` passed; the [kit verifier](reference/rust.md#build-a-private-preview-kit) checked the three pins and extracted into a new private directory. This build is **unsigned**. The earlier same-host reproduction and synthetic signature exercise do not authenticate it.

| Input | SHA-256 |
|---|---|
| Archive | `04a9a410d9428be928720f5eda5b2493faaf31d21986840a7fdec4ca115d270d` |
| Extracted host | `2673bf592d6262afc632b333789fa00c7b07a9dea69745cc7741f9e25054b900` |
| Shell image | `14c36f7167b1439befb1f2b270f6f640a22b8c2f3f4705deffc84c786180e516` |
| OMP 19.8.14 | `91383cac9bee60ff5c4c8434a4121766828c4b1e2639c5ef4e0a85637c6a725a` |
| Six-control runner | `afc755a47b0045ad7f094062c960622e6936d845dba2c03852a5d16441573384` |

**Repeated on this extraction, not carried over:**

- **R1/D2:** publish → rename → reuse the same confirmation. Refused with an unchanged registry inventory (paths, modes and content); a new preview and approval succeeded. Both ancestries and local histories verified. Run `python3 -IB scripts/rust-settings-crash.py --bay "$KIT/bay" --sha256 "$host"` under the delegated scope with Python-enabled GDB. The overlapping preview, two fork publication cuts, three rename cuts and five settings cuts passed. [Rollback](reference/rust.md#rehearse-an-upgrade-and-rollback) from `15b65315` with disposable data and separate registries passed all five refusal categories and cleanup.
- **D0–D5:** repeated `rust-review.py`, `rust-storage.py`, resources, routes, grace, adapter, palette and syscall exchange checks using the offline procedures below at the new revision. Private review cleanup completed. All 16 exchange interruptions and ten stale refusals passed. The workload memory controller was still unavailable.
- **D2/D4:** repeated the [cold recovery matrix](#d2d4--15b65315--cold-recovery-and-reentry--partial) and private terminal checks below with the successor. Synced state survived; the unsynced byte reverted. Both reentries preserved the expected retained trees. Diskless OMP recovery, paired ancestry, offline Pi, reattachment and both scripted three-tab cases passed. These are not model turns or a second physical machine.

**Unmet at retirement:** do not run the [operator sequence](#d6--same-host-reproduction-and-remaining-operator-steps) with this build. Independent rebuild, trusted distribution, independent restore, all six guarded controls, workload costs and operator approval remain open. No model retry on the original host.

#### Why prior qualification was retired

| Gate | What changed since `8085644d48` | What to test again on the replacement |
|---|---|---|
| D0, D1, D4 | Exact UUID selection, generation-bound launch and reviewed terminal entry (`73c0ae1`, `84df61f`, `ca5f31f`) | Stale selection, rename, cold start, warm attachment and interrupted continuation |
| D1, D3 | Bound broker approvals for managed runs and Trials, account withdrawal and decision history (`d2d6869`, `caeb9f4`, `11f7751`) | Withheld old grants, model and Git allow/deny, withdrawal during a request and unresolved outcomes |
| D0, D2 | Durable rename, profile adoption and exact home rollback set (`80a0444`, `3c00781`, `313ae0a`) | Interrupt each cutover; refuse stale recovery and preserve later private edits |
| D2, D5 | Shared-object verification, single-use key reviews and key continuity (`8e2496f`, `d3c95a6`, `5a26658`) | Recover encrypted conversations with independent keys, test rolling expiry and repeat old → new → independent old rollback |
| D4, D5 | Incomplete Git observation and narrow recovery reviews (`3eba4ed`, `9ba4452`, `6dd9ada`) | Unknown Git state, exact recovery scope, cancellation, host exchange and Undo |

**R1/D2 · Fork publication · Partial.** `7464a8d7b4`, Linux x86-64 debug `ed8c11cbd84ff3a0b078f3f6a26af9a281df0782b59cf35e90da30033e21850c`. Run `cargo test --offline --locked -p bay-cli --test draft --test groups -- fork explicit_process_and_recovery single_member_kit encrypted_conversation`. The reused confirmation after rename failed without a new workspace, registration or changed receipt. New approval and an unrelated name both succeeded. The [interruption fixture](../scripts/rust-settings-crash.py) paused a preview during an overlapping publication and rename, then confirmed the preview expired. Loss after marker publication alone left no workspace. Loss after the workspace rename left an intact, verifiable workspace recoverable by reviewed registration backfill. Both consumed the review. These tests simulate process death, not physical media loss.

#### Historical build · `15b65315` · retired

**Historical inputs only.** The first clean source export at `ccb933888a` failed to compile because the storage viewer module had not shipped. The corrected source `b0f4e526fdaca9ed5c514830a0473b8238793527` includes the module and keyboard action. `make rust-package` passed with frozen dependencies and Rust 1.85.1. [Verification](reference/rust.md#build-a-private-preview-kit) matched all three digests in a new private extraction. No signature was supplied.

| Input | SHA-256 |
|---|---|
| Archive | `095fdfc2e54577fc18a3a597d60d38620dd83f554a9c42f12a269176beab581d` |
| Extracted Bay | `15b6531582ae785f0ee5e64e8ddbe41d4660c717ca8b07115f693217daf1260d` |
| Shell image | `14c36f7167b1439befb1f2b270f6f640a22b8c2f3f4705deffc84c786180e516` |
| Linux Process OMP 19.8.14 | `91383cac9bee60ff5c4c8434a4121766828c4b1e2639c5ef4e0a85637c6a725a` |
| Six-control runner, frozen at `b0f4e526fd` | `afc755a47b0045ad7f094062c960622e6936d845dba2c03852a5d16441573384` |

**What passed on this extraction** · Linux `7.3.8-1-cachyos`, isolated synthetic registries. Use the delegated scope in the [quiet-host procedure](#fresh-six-control-run) for each drill except storage, which creates its own bounded scope. Do not run the six controls as part of these offline checks.

- **D0–D2:** `rust-review.py --bay "$KIT/bay" --sha256 "$host" --card "$checkout" --omp "$OMP" --out "$private/review.jsonl"` passed noncreating discovery, competing creators, refused launches, two separate Draft writers, nested offline OMP, controller interruption and verified cleanup. Use the frozen source directory as `checkout`, a fresh private directory and the dedicated fixture environment below.
- **D2:** [Cold rollback](reference/rust.md#rehearse-an-upgrade-and-rollback) used `5836fd84` only as the previous controller. The prior, upgraded and independently rolled-back inventories matched. The later export matched its inert import separately. `rust-storage.py --bay "$KIT/bay"` passed reserve refusal, encrypted reset, group recovery and out-of-space cuts at backup, journal, lock and receipt.
- **D0/D2:** [Settings interruption drill](../scripts/rust-settings-crash.py) at `4855e992e9`: `python3 -IB scripts/rust-settings-crash.py --bay "$KIT/bay" --sha256 "$host"`. Three rename and five profile publication cuts verified generation, both profile pins, preserved history and refusal to overwrite a later private edit. Requires Python-enabled GDB on Linux x86-64. These are process interruptions, not sudden power loss.
- **D3–D5:** `rust-resources.py`, `rust-routes.py`, `rust-grace.py`, `rust-adapter.py` and `rust-palette.py` each passed with `--bay "$KIT/bay"`. The outer lab had memory accounting; the Bay workload scope reported no memory controller. The offline review timed prompts and checked anonymous-memory reclamation, not sustained performance under model load. `rust-exchange-crash.py --bay "$KIT/bay" --syscall` passed six forward, six Undo and four recovery cuts, plus ten stale refusals.
- **Host CLI:** twelve selected [Draft tests](../crates/bay-cli/tests/draft.rs) passed with the harness compiled with `CARGO_BIN_EXE_bay` pointing to the extracted host. An independent Linux file-open watch observed that executable in each case. These covered key substitution and recovery after expiry, shell-branch export, inherited retention warnings, account and credential review, emergency withdrawal, decision history, rename, malformed preferences and shared tool verification and repair. The key cases used synthetic Pi records, not a model.

No six-control result was obtained on this retired build. Keep it for isolated rollback tests only. Do not share a registry between versions.

#### D6 · Same-host reproduction and remaining operator steps

**Byte-identical, not just functionally equivalent.** A second export of `b0f4e526fd` in a different directory started with empty host and guest targets and reused the locked dependency caches. `CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=5 make rust-package` passed including the extracted workspace controls. `cmp` matched the complete tarball, GNU host and guest `shell.tar` against the first kit. Both runs shared this Linux machine, toolchain and cache trust. No independent builder has attested either artifact.

Build inputs: Rust/Cargo 1.85.1 (LLVM 19.1.7), GCC 16.2.1, GNU ld 2.47, GNU tar 1.35, Python 3.14.10. `Cargo.lock` SHA-256 `bd144323b799c3907028be6f4dc9ccc68d4920f3c34c5ade23c2b9eb41844679`. See [offline package prerequisites](reference/rust.md#build-a-private-preview-kit).

A disposable test signer verified the rebuilt archive. The verifier refused the wrong namespace, principal, each mismatched digest, writable trust policy and occupied output, with no overwrite. This is **not** a project signature. Both copies passed the [rollback drill](reference/rust.md#rehearse-an-upgrade-and-rollback) at `dc4afce9dd` against the previous host, including a distinct pinned tree, four separate registry owners and the expected refusal messages. A duplicate fork name does not prove single-use approval. Supplying the archive digest instead of the host digest failed before a receipt was created.

##### Independent operator sequence

**Future approved successor only — stop at the first failed gate:**

1. Obtain the pinned source and toolchain independently. In an isolated, trusted build environment, build from empty targets. `make rust-package` runs its own newly built host for smoke tests using **locally derived** pins. This is not independent verification. On the receiving machine, run the [read-only verifier](reference/rust.md#build-a-private-preview-kit) without `--out`, using all three independently obtained candidate hashes. Do not execute a received artifact that differs. Treat any mismatch as a separate build. Before distribution provision a trusted release principal and [verify its signature](reference/rust.md#check-an-operator-signature).
2. Use a dedicated unprivileged account with no personal registry, credentials or existing Herdr server. Restore a synthetic encrypted backup on that destination from a separate copy, with keys delivered separately. Compare the original inventories, history, private notes and conversation; verify no inherited grants or host binding. Rehearse rollback with separate registries and retain both archives.
3. Under the unchanged guard, run the [six controls](#fresh-six-control-run) once as one set. Retain failures and cleanup outcomes. Review both arithmetic verdicts, actual edits, child isolation, cold continuation and cost against the ordinary-folder baseline. No pressure retries or pooling receipts from different attempts.
4. Seek explicit operator review against the [daily acceptance criteria](planning/daily-agent.md#d6-daily-use-decision-and-staged-adoption). Only after approval and [segregation of unrestricted agents](operator-boundaries.md) consider one backed-up, low-value **Draft**. No automatic Live, account access or fleet rollout.

#### D2/D4 · `15b65315` · cold recovery and reentry · Partial

These observations were originally recorded on `15b65315` with [recovery harness](../scripts/rust-recovery.py) `14a2aac1b1`. The historical rerun used `2673bf59` and the frozen `7464a8d7b4` checkout, including the private terminal checks below. Unprivileged QEMU/KVM, paired `kernel` SHA-256 `95b0546edc55fc4da22f482a2caae2be2a7b6afe3a213b274d6fdf762431e2b3`, `initrd` `00b5e0f97436d5a72bf55b53475bade8dd00d4e19aad67bd2aa4d675e33132d4`. Run `python3 -IB scripts/rust-recovery.py --bay "$KIT/bay" --boot "$BAY_QEMU_BOOT"` once for each row. It creates a bounded scope and private disks when needed. All guests stopped.

| Additional options | Observed |
|---|---|
| None | Source-free, networkless guest recovered paired and host-only trees and the complete Restore preimage without inheriting Undo or exchange authority. Reviewed status transfer passed. |
| `--omp "$OMP"` | A scripted native journal was imported twice on the host. Both journals and sidecars matched the withheld source apart from new IDs. The selected first import remained the cold target. After removing warm data and deleting the source, a diskless guest refused the archive key for the conversation, restored with the separate key, then refused replay. Verified ancestry, local history, entry and project after both attempts. |
| `--reboot --active-writer --inflight` | Synced files survived. The last unsynced byte reverted. Bash reentry added one Stop point. |
| `--reboot --after-stop manual --guest-omp "$OMP"` | Three trees at boot. Both dirty roots survived. Bash and offline OMP each left the same three points. |
| `--reboot --after-stop minimal --guest-omp "$OMP"` | Four trees at boot, including the acknowledged Stop. Each reentry added a Stop point and expired the oldest rolling point. Beginning and the acknowledged Stop remained; not all four original IDs survived. |
| `--reboot --after-stop explicit --guest-omp "$OMP"` | Manual policy plus explicit Save and Stop. Four trees at boot and the same four after both reentries. |

The harness independently extracted each retained tree after each reentry. The guest OMP extension ran with `--no-session`; this demonstrates file and executable recovery, not model continuation. A separate kernel on one machine is not an independent device or physical power-loss test.

**Private terminal checks.** In separate delegated scopes, `scripts/rust-workspaces.py --bay "$KIT/bay" --pi-only --pi "$PI"` passed offline native resume, encrypted History and missing-key recovery with Pi SHA-256 `f399e8d4ac4c1cc4d872ba050c6d34dce7af139d60657693e93540dfc1338bf0`. With pyte, run `scripts/rust-daily.py --bay "$KIT/bay" --omp "$OMP"` separately with `--reattach-only`, `--tabs-only` and `--tabs-stop-only`. In-flight and idle rejoin preserved input and journal identity. Each three-tab case verified two Stop generations, six fresh imports and unchanged selections. These use scripted replies and do not count toward the six controls.

### Historical evidence only · `5836fd84` · not a pilot candidate

The earlier `bef43c0d` run below has two passes, a pressure refusal before model work and three missing controls. None transfers to `5836fd84` or any later host. This Linux x86-64 preview was built with `make rust-package` from host sources at `8085644d48` and extracted with [the kit verifier](../scripts/rust-verify-kit.py). No model sequence was retried on the pressured host. These local hashes identify observations, not a signature.

| Input | SHA-256 |
|---|---|
| Archive | `9602df7cbd63754c02db64a470a7f4c6b7bf4c0f94257679176880b3d0686e66` |
| Extracted Bay | `5836fd84d620731a568be47199c2d4984a49a8f2d50e6499b1c736d8b1a77de9` |
| Shell image | `14c36f7167b1439befb1f2b270f6f640a22b8c2f3f4705deffc84c786180e516` |
| Linux Process OMP 19.8.14 | `91383cac9bee60ff5c4c8434a4121766828c4b1e2639c5ef4e0a85637c6a725a` |
| Six-control runner at `165ba5769e` | `afc755a47b0045ad7f094062c960622e6936d845dba2c03852a5d16441573384` |

**Archived test card.** The following results, commands and unfinished checks describe the retired kit at the time of measurement. Do not run them against it. For new evidence use the [replacement procedure](#fresh-six-control-run).

| Gate | Observation | Still required |
|---|---|---|
| D0–D1 | `rust-review.py` with private Herdr: noncreating discovery, one winner among competing creators, bad lock, missing store, missing tool and denied user namespaces refused. Two Drafts wrote separately, including nested offline OMP. | Real parent and child model requests and live route withdrawal remained unverified. |
| D2 | Same review: controller loss preserved the newer Draft, original, private note and retained history. `rust-storage.py` recovered after ENOSPC at backup, journal, lock and receipt. `rust-rollback.py` restored both archives, previous `bef43c0d` → candidate → independent previous-version fork. | Independent restore on the destination platform, not just another kernel here. |
| D3–D4 | `rust-resources.py` and `rust-palette.py` passed scoped terminal, observer, identity and cancellation cases. Networkless guest restored encrypted OMP data without the source. | All six [daily controls](planning/daily-agent.md#d6-daily-use-decision-and-staged-adoption) including cold continuation and actual model edits; multi-tab pressure and outcome checks remain separate. |
| D5 | `rust-exchange-crash.py --syscall`: 6 forward cuts, 6 Undo cuts, 4 recovery cuts and 10 stale refusals. | Verify the same protections through the full assisted workflow. |
| D6 | Warm reattach 1.88, 1.73 and 2.01 ms; native 1.32, 1.20 and 1.43 ms. Two-Draft lab anonymous memory 34,770,944 → 78,061,568 → 248,504,320 → 38,526,976 bytes. | Short-session CPU remains above target. No operator approval, fleet or production claim. |

**Guest loss with a writer attached.** In the first Minimal drill, the guest's title sequence ran into the serial proof line. The host correctly refused the incomplete sequence before the cut. Recovery harness `4fc0020308` separates each report from terminal output; the host parser still requires an exact line prefix. Prepare [Q35/KVM](reference/rust.md#full-vm--q35-on-linux), the private `.build` directory and a disposable ext4 disk. Run `python3 -IB scripts/rust-recovery.py --bay "$KIT/bay" --boot "$BAY_QEMU_BOOT" --reboot --after-stop POLICY --guest-omp "$OMP"` separately with `minimal`, `manual`, `explicit`. All three recovered project and home writes after killing QEMU immediately on Stop acknowledgment, without another guest sync. OMP re-read them without the source executable. All earlier points survived (4, 3, 4 total respectively). The separate `--reboot --active-writer --inflight` drill retained synced state but lost the last unsynced byte. Diskless recovery with and without `--omp "$OMP"` passed, including the separate host and paired histories. None establishes physical device durability.

**Terminal controls · Partial.** Same extracted host, Linux Process, private PTYs. Under the scope below run `python3 -IB scripts/rust-routes.py --bay "$KIT/bay"` for redacted policy, stale settings review and rename (the old test expected a removed footer hint; use the updated drill). Repeat with `rust-grace.py` and `rust-adapter.py` for detach, delayed shutdown, save failure, sibling survival and lost transfer replies. With pyte 0.8.2 run `scripts/rust-daily.py --bay "$KIT/bay" --omp "$OMP"` separately with `--reattach-only`, `--tabs-only`, `--tabs-stop-only`, without receipts. In-flight and idle rejoin preserved input and the selected journal. Three concurrent OMP terminals verified private writes, journals, encrypted Stop points and fresh-ID imports. Both withdrawal and Stop closed the affected stream without completing it or interrupting peers. Each drill saw six primary and fourteen auxiliary requests. Scope snapshots at the two barriers: 1,935 / 1,842 MiB and 1,978 / 1,845 MiB respectively. These were scripted replies, not actual model evaluations or capacity limits.

**D2/D4 · Restore the earlier conversation after an interruption.** Repeated both three-terminal controls with the [two-generation check](../scripts/rust_tabs.py) on the same kit. Each imported the latest and then the earlier encrypted Stop for all three Drafts. All six fresh journals matched the independently retained bytes of their own generation except for the header ID. Neither import changed an existing journal or cold selection. Withdrawal preserved the interrupted reply. In the authorized Stop case OMP had journaled the second user prompt; the drill allows it to be absent if Stop comes earlier. A changed title does not count as a user message. Neither interruption produced a completed answer. Host and scope full avg10 were zero at both barriers in each run. This is not a guarantee that input visible on screen has reached storage.

**Cost.** Use the [phase procedure](#d6--where-the-cpu-time-went) below and omit `--phases "$fixture"` for the short session. Three samples, native → Draft, median / p95 wall ms: Git 9.44 / 10.21 → 8.86 / 9.77, incremental Rust 18.61 / 18.78 → 18.30 / 18.48, watcher 0.059 / 0.062 → 0.074 / 0.075. Whole-scope CPU including launch and Stop 159.56 → 201.60 ms (+26%). Warm edit CPU medians 32.41 → 31.51 ms repeated and 33.49 → 34.23 ms varied. This small sample cannot establish a general overhead percentage.

<details>
<summary>What costs time in a short session?</summary>

Same `5836fd84` host, no runtime changes. Repeat the [guarded phase command](#d6--where-the-cpu-time-went) three times per fixture, alternating `repeated` and `varied`. Each invocation uses a fresh registry, native then Draft, one cold edit and three warm edits. Whole-scope CPU includes the driver and descendants. Each cell is **median / maximum** in ms across three invocations, not a fleet estimate.

| Fixture | Boundary | Native CPU | Draft CPU | Native wall | Draft wall |
|---|---|---:|---:|---:|---:|
| Repeated | Launch to shell reply | 1.97 / 2.22 | 27.95 / 28.90 | 1.78 / 2.28 | 39.12 / 39.55 |
| Repeated | First edit | 53.75 / 54.65 | 53.06 / 55.38 | 53.68 / 54.18 | 52.95 / 54.94 |
| Repeated | Stop with save | — | 22.50 / 23.08 | — | 34.94 / 35.45 |
| Varied | Launch to shell reply | 2.08 / 2.11 | 42.50 / 42.99 | 1.88 / 1.92 | 57.77 / 58.09 |
| Varied | First edit | 54.67 / 54.82 | 53.63 / 55.34 | 54.30 / 54.33 | 53.43 / 54.85 |
| Varied | Stop with save | — | 49.57 / 51.29 | — | 63.75 / 64.07 |

`launch_to_shell` ends after a shell builtin answers, not when the PTY appears. The old `first_command` measured this handshake. `first_edit` includes starting Python, installing the watcher, replacing the source, observing the rename, Git status, hashing and Rust metadata compilation. Workload outputs matched, including the cold edit. `stop_after_edits` ends at ordinary Stop acknowledgment. The driver separately verified the new checkpoint, changed tree and Beginning parent before any later save. Native has no matching durable checkpoint operation.

The measurable premium here was at the two ends of a session, not the first edit. Reattach to a trusted running Draft to avoid repeated launches; detach is **not** a durable Stop. The larger Git object also changes the varied fixture. These intervals exclude result collection and detach; adding them does not reproduce `bay exec` batch timing. The short-session target remains open.

</details>

<details>
<summary>Independent history optimization · not the pinned kit</summary>

D2/D6 · Partial. Separate optimized host `cf3949d3c3750b9354f9b743c3839148f6b86bfecaab9763573e10e7af09d3c5`, identical Linux toolchain. Run the same guarded phase command with each host separately, three pairs per fixture, reversing order for pair two. Medians, **CPU / wall milliseconds**, pinned `5836fd84` → separate build:

| Fixture | Launch to shell | First edit | Stop with save |
|---|---|---|---|
| Repeated | 27.36 / 42.05 → 24.36 / 34.68 | 55.50 / 55.01 → 54.74 / 54.53 | 21.73 / 34.27 → 20.13 / 33.09 |
| Varied | 41.43 / 54.94 → 32.79 / 43.08 | 56.72 / 56.20 → 55.87 / 55.92 | 50.41 / 62.99 → 40.92 / 53.34 |

A paired Beginning usually names the same immutable file objects twice. Bay still recomputes **both** tree digests, but verifies those objects once when the full entry maps match. Different Git indexes still require both walks, even when Apply matched every project file. [Negative cases](../crates/bay-history/tests/lifecycle.rs) withheld a shared object and then each divergent index independently; single and whole-history checks refused until repair. No reuse across locks, skipped flush, session change or on-disk format change. This does not requalify the build against D0–D6.

</details>

### Fresh six-control run

**On hold.** No build is approved for this run. See the [handoff
decision](#d6--quiet-host-handoff--evaluation-only) before preparing a
machine. The procedures below describe the evidence format only.

**New collection: bind every control before launch.** Use the separately reviewed [attempt coordinator](../scripts/rust-daily-attempt.py) next to the frozen runner. It does not change the runner inputs. The six controls must come from one fresh attempt. Do not pass a directory of loose `bay-daily-2` receipts as evidence of a single attempt, even if their pins match. Old receipts remain historical observations only. This does not authorize a pilot or another model run on the original machine.

**D6 · Independently reviewed inputs · Partial.** For a future authorized
attempt only, stage these three reviewed files beside the unchanged
runner in a separate trusted checkout. Do not edit a frozen extraction.
Check their hashes and the runner independently before use.

| Fresh-attempt tool | SHA-256 |
|---|---|
| [Coordinator](../scripts/rust-daily-attempt.py) | `74d0b721f39881282b66150338e7c384c465d2ee89d84d9ea71f71f0959a44c4` |
| [Offline checker](../scripts/rust-daily-evidence.py) | `7ce9adfd6fb51859131822502578327dac434b74c8095c3a2fc14f0669fc12b8` |
| [Kit verifier](../scripts/rust-verify-kit.py) | `1028964130f288ab0a32d46913c709feed6fb7830e5de7283c1a27fb13a9febd` |

**Historical inspection only.** For evidence bound to the previous pair,
use `status` or `check` from revision `aca93e136347577bfde78af21d74a3ed5e24a2b7`
with coordinator `e2b4781444ce0718427a55caa937222cd5dceec834e83aeffb282f006545a945`
and checker `5ebf298f75f13e3dccd2e12355acb48f51b9f68e44ebad1c74f2cb5c40e3f2dd`.
Do not run, extend, rewrite or combine those records. Old pin manifests
cannot authorize a fresh attempt.

Keep `KIT` private and separate from registry, archive and receipt
paths. Use the independently approved archive, host and guest hashes,
**not** hashes derived from the received files. For a signed handoff
also supply [all three signature options](reference/rust.md#check-an-operator-signature).
Stop on any failure, never downgrade a signed check to digest-only.

```sh
python3 -IB scripts/rust-verify-kit.py "$archive" \
  --archive-sha256 "$archive_sha256" --host-sha256 "$host_sha256" \
  --guest-sha256 "$guest_sha256" --check-dir "$KIT" || exit 1
```

`prepare`, each pre-launch decision and `check` require the exact
[private extraction](reference/rust.md#recheck-a-copied-kit-without-launching-it)
and matching archive. The coordinator checks the verifier hash before
loading those same bytes. This checks consistency, not authorization.
Neither checker command launches a control. Set `pins` to a new file
in a private directory. Use the same host, tools, interpreter, CPU
affinity and resource settings as the trial:

```sh
systemd-run --user --scope --quiet -p Delegate=yes -p MemoryMax=10G \
  -p MemorySwapMax=0 -p TasksMax=2048 python3 -IB scripts/rust-daily-evidence.py prepare \
  --kit "$KIT" --archive "$archive" --omp "$OMP" --qwen3 "$MODEL" \
  --fixtures "$BAY_E2E_FIXTURES" --out "$pins"
```

Compare the manifest with the candidate and fixture hashes, and independently review system tools and effective limits. Keep its **approved** `pins_sha256` separately as `expected_pins`. Do not derive the expected digest from returned files after the run. Keep the printed attempt ID separately. A new attempt requires a new directory, never a retry in an existing one. After the single attempt:

```sh
python3 -IB scripts/rust-daily-evidence.py check "$receipts/attempt.jsonl" \
  --pins "$pins" --pins-sha256 "$expected_pins" --attempt "$attempt" \
  --kit "$KIT" --archive "$archive"
```

`check` compares each receipt's subset of eleven input hashes and all recorded limits. Exit 2 rejects mismatches; 1 means blocked; 0 means comparable execution only. Inspect `quality_status` (`correct`, `incorrect`, `not_observed`) alongside both scores, even on exit 0. Matching archive and shell bytes before and after do not attest which files ran. An operator could rewrite the ledger. Static limits are not pressure measurements. Independent provenance, recovery, workload cost and operator approval remain separate.

**Before each control**, the coordinator checks the independently approved manifest digest, candidate, shell, archive, frozen runner and tool/fixture hashes. Use an absolute `BAY_E2E_FIXTURES`. A missing, unreadable or changed input seals the attempt with `blocked_before` naming the unlaunched control. Earlier results remain intact. A scripted-only rehearsal also needs approved pins but does not open model files. The coordinator compares the actual receipt's input subset and effective scope limits **after** execution. An approval mismatch preserves the receipt and invalidates the attempt (exit 2). These checks do not prevent changes between hashing and execution. Inspect older attempts only with the exact coordinator recorded when they were created.

Local Linux rehearsal: `python3 -IB tests/e2e/test_daily_card.py` passed 19 tests, including replacement, missing and unreadable files and mismatched receipt inputs and affinity. Preparation produced a private 0400 manifest and refused reuse. After a real scripted withdrawal with the frozen host and runner, replacing a disposable Herdr fixture before the second admission left the first receipt byte-identical. Exactly one scope launched. The offline check returned 1, blocked before `journal-cut-only`. No model execution or independent qualification.

**Rehearsal only:** `python3 -IB tests/e2e/test_daily_card.py` (16 tests) includes swapped events between attempts with identical inner bytes, duplicate and reordered controls, failed launcher, interrupted header and admission refusal. `run --scripted-only` instead of `--qwen3 "$MODEL"` on `2673bf59` passed withdrawal and journal-cut, returned 1 with all four model controls missing, and refused reuse without changing ledger bytes. This attempt cannot be extended into a complete set.

<details>
<summary>Historical protocol · 2673bf59 · do not run</summary>

These pins are retained to interpret historical evidence, not for reuse.

Use a dedicated unprivileged test account. Verify the archive, host and image first using the [independent-pin procedure](reference/rust.md#build-a-private-preview-kit). Set `KIT` to that extraction, `OMP` to the verified native executable, `MODEL` to the pinned Qwen3 1.7B Q8_0 GGUF and `BAY_E2E_FIXTURES` to an absolute trusted fixture directory with `bin/herdr`, `llama/llama-server` and its libraries. Require the same first-party test sources throughout. Validate tool provenance separately. Never use an existing Herdr server or a logged-in home. Use [the isolation and recovery checklist](planning/daily-agent.md#qualification-boundary) first.

Prepare the [Process pilot tools](reference/rust.md#reproduce-the-private-omp-pilot), including `cc`, `make` and `prlimit`. The [historical inputs](#historical-candidate--2673bf59--offline-evaluation-only) and frozen sources from `7464a8d7b4` were specific to the retired evaluation. Each step has its own scope. Any nonzero exit stops the sequence. An incorrect model answer can exit zero; inspect `model_correct` separately. Preserve the directory, never combine attempts and do not retry on pressure.

```sh
(
  set -euo pipefail
  umask 077
  : "${KIT:?}" "${OMP:?}" "${MODEL:?}" "${BAY_E2E_FIXTURES:?}"
  : "${archive:?}" "${pins:?}" "${expected_pins:?}"
  for tool in cc make prlimit systemd-run; do command -v "$tool" >/dev/null; done
  export BAY_E2E_FIXTURES
  python3 -IB - <<'PY'
from hashlib import sha256
from os import environ
from pathlib import Path
from runpy import run_path

card = run_path('scripts/rust_daily_card.py')
runner = sha256()
for source in card['SOURCES']:
    runner.update(sha256((card['ROOT'] / source).read_bytes()).digest())
if runner.hexdigest() != 'afc755a47b0045ad7f094062c960622e6936d845dba2c03852a5d16441573384':
    raise SystemExit('unexpected daily runner')
server_dir = Path(environ['BAY_E2E_FIXTURES']) / 'llama'
libraries = card['libraries']
if libraries(server_dir) != '522a1533100c6dcefe8a7ac7fcedaa5815f71f7451704c0ed59d8c82783bf838':
    raise SystemExit('unexpected model server libraries')
PY
  host=2673bf592d6262afc632b333789fa00c7b07a9dea69745cc7741f9e25054b900
  test "$(sha256sum < "$KIT/shell.tar" | cut -d' ' -f1)" = 14c36f7167b1439befb1f2b270f6f640a22b8c2f3f4705deffc84c786180e516
  test "$(sha256sum < "$KIT/bay" | cut -d' ' -f1)" = "$host"
  test "$(sha256sum < "$BAY_E2E_FIXTURES/bin/herdr" | cut -d' ' -f1)" = 14d9e8bc8b4a9e0118d77c32266f76d461f09b40342eb23752960bd89f59929d
  test "$(sha256sum < "$BAY_E2E_FIXTURES/llama/llama-server" | cut -d' ' -f1)" = b2a258d5aa30eb78174382fce65f3b7eb7248b3f5e5a68458a96b948818978e8
  test "$(sha256sum < "$OMP" | cut -d' ' -f1)" = 91383cac9bee60ff5c4c8434a4121766828c4b1e2639c5ef4e0a85637c6a725a
  test "$(sha256sum < "$MODEL" | cut -d' ' -f1)" = 061b54daade076b5d3362dac252678d17da8c68f07560be70818cace6590cb1a
  test "$(sha256sum < scripts/rust-daily-attempt.py | cut -d' ' -f1)" = e2b4781444ce0718427a55caa937222cd5dceec834e83aeffb282f006545a945
  test "$(sha256sum < scripts/rust-daily-evidence.py | cut -d' ' -f1)" = 5ebf298f75f13e3dccd2e12355acb48f51b9f68e44ebad1c74f2cb5c40e3f2dd
  receipts=$(mktemp -d /tmp/bay-daily.XXXXXXXX)/run
  printf 'Private evidence: %s\n' "$receipts"
  python3 -IB scripts/rust-daily-attempt.py run --bay "$KIT/bay" --omp "$OMP" \
    --archive "$archive" --pins "$pins" --pins-sha256 "$expected_pins" \
    --sha256 "$host" --runner afc755a47b0045ad7f094062c960622e6936d845dba2c03852a5d16441573384 \
    --out "$receipts" --qwen3 "$MODEL"
)
```

To **inspect only**, set `receipts` to the printed directory, `attempt` to the saved attempt ID and `host` to the expected host SHA-256. Run `python3 -IB scripts/rust-daily-attempt.py status "$receipts/attempt.jsonl" --attempt "$attempt" --sha256 "$host"`. Exit 1 means blocked (missing, interrupted or failed controls); 2 means invalid, mixed or unreadable evidence. Exit 0 means comparable **evaluation** only. Compare the emitted coordinator, runner and OMP pins and inspect `model_correct` separately. Retain any partial records for reconciliation. Do not publish the private ledger.

</details>

### Process terminal controls · 2026-12-26 · D4 partial

**W1/W4 · Short panes and shutdown settings · Partial.** Linux debug `cb7ae29270df06603b2c20c4948d3d84f64a4058df1190772b7f75827fca8d26`. Under the delegated scope, run `python3 -IB scripts/rust-palette.py --bay "$bay"`, `python3 -IB scripts/rust-routes.py --bay "$bay" --pi "$pi"` and `python3 -IB scripts/rust-grace.py --bay "$bay"` separately.

- Plain and dumb terminals distinguished quoted labels from actual protection and conversation coverage. At 60×12, the PTY verified rename and label cancellation, Live path replacement and Undo, session-only import without reselection, and unchanged files and receipts after Everything imported a second conversation. It exercised Apply and Absorb in both directions, rejected early confirmation and delete-versus-edit conflicts, and reconstructed both linked receipt IDs. The paired read-only comparison ran at 78×12.
- The settings preview distinguished the 600-second Gentrix preset, an explicit zero and disabled empty shutdown with an independent idle timeout. The Process drill covered detached work, interrupted shutdown, failed capture and cold reopen. MicroVM and full VM **configuration** tests report no host empty monitor; they did not boot guests.
- The wide saved-Apply test caught a missing toggle hint after the narrow transfer fixture passed. With the corrected hint and receipt checks, debug `92895399c49cd53201c8d7b54386ed9bce5a7dbcdf510d37eee7a659201d60fb` passed `scripts/rust-workspaces.py --exchange-only` and `scripts/rust-exchange-crash.py --syscall`: six forward cuts, six Undo cuts, four recovery cuts and ten stale confirmation refusals. These are disposable local controls, not a rerun of the pinned release candidate.

**D2/W4 · Unverified native resume.** Linux debug `2f63998d267ab38a8c122302642847a2d777cadb0ad7758e16ca679b37806c8e`, same Pi setup below. Open, detach, rejoin and Stop before sending a message. Open a shell and stop it. `bay entry status` reported `missing` with the prior selection intact and no resume target; `bay checkpoint list --sessions` was empty. Explicit `bay entry reset` left all three checkpoints unchanged, and the next Pi launch used a fresh ID. The [Draft cases](../crates/bay-cli/tests/draft.rs) distinguished missing, duplicate, unsupported and torn journals without exposing record contents. Returning the exact file restored the original selection. Pi offline recovery and OMP scripted reattachment passed. Bay cannot prove why a journal is absent.

**W3/W4 · Process Pi readiness · Partial.** Linux debug `e884f0d8dc22068a50775548f22b68ed94d4928be18f640e977ba8e184f1189c`, Pi `f399e8d4ac4c1cc4d872ba050c6d34dce7af139d60657693e93540dfc1338bf0`. Use the delegated scope above with `python3 -IB scripts/rust-routes.py --bay "$bay" --pi "$pi"` and `python3 -IB scripts/rust-workspaces.py --bay "$bay" --pi-only --pi "$pi"`. The service review distinguished a staged Pi with an eligible model route from the same Pi after credential withdrawal. No secret or target text appeared. The first debug enrollment exceeded the route test's five-second window; optional binary staging now uses the same 30-second limit as the Pi drill. For an empty offline Draft configured with the synthetic `bench/qwen` model, cold Open showed Pi staged, no route, provider not verified. Detach and reopen, then Stop and enter via `bay shell`; neither printed a cold agent notice. Stopping before a saved turn warned of missing conversation coverage. The separate selected-history exercise and OMP `--reattach-only` passed. No Pi inference or login was tested.

**W4 · Exact UUID search · Partial.** Linux debug `523f48676ddac431bcec9a42c696d558b6f06f3fa68950078c57490e1c64e71e`, separate from the D6 host. Run `python3 -IB scripts/rust-palette.py --bay target/debug/bay` and `python3 -IB scripts/rust-routes.py --bay target/debug/bay` in disposable scopes. A selected Draft named `archive-<other UUID>` previously remained eligible during a full-ID search. The full-screen and read-only consoles now exclude that name. Uppercase full ID, refresh and Next open kept the intended UUID; an absent UUID embedded in a name produced no matches. No saves or workspace launches. The route drill also verified filter clearing after rename. This concerns the console search field, not a change to the CLI's selector syntax.

These are developer builds, **not** a combined release result. Both used OMP 19.8.14 (`91383cac9bee60ff5c4c8434a4121766828c4b1e2639c5ef4e0a85637c6a725a`) with synthetic private homes. No user subscription, production workspace or remote model.

**BAY-22 · Historical TestShield evidence only; [D4](planning/daily-agent.md#d4-real-omp-herdr-and-exact-continuation) regression criterion remains open on the current candidate.** TestShield reported `34c0378fd021f3adbf0bd3626ac8a40ef932cade`, host SHA-256 `06a9ce682ba4c29e5513a89f0cb953fa36f5d35c4c0c9473d27aa7c8d8f8fe71`, OMP 19.8.14, local Qwen and three 100×26 PTYs. Two Drafts shared an original; one used a separate original. After all old OMP processes exited, both simultaneous three-client cold-open waves restored the same three exact journal paths with zero new provider requests through render. First Qwen label: 852–875 ms, **not inference latency**. HTTP requests overlapped; GPU concurrency was not measured.

On a future admitted candidate repeat both waves with distinct prompt tags and private markers. Stop one Bay while its peers are in flight, then withdraw only the stopped Bay's route. Keep peer PIDs and successful replies intact. After the second cold restart require that Bay's next main turn alone to show 403 and `stopReason=error` without forwarding its tag; both peers must succeed. TestShield observed ten successful main turns and one expected denial, with all 12 points including nine encrypted saves verified **serially**. Short idle warm reattach preserved unsent input. This does not cover BAY-11 long-stream replay, BAY-18 concurrent verification or revocation during an active request. The lab withdrew all grants and stopped its clients, observer and server.

**OMP-02 · Separate composer observation.** On that build the literal `No_PREDICTION` appeared on empty composer lines and in `composer-prediction` usage, not in main replies. Typed text replaced it. Count prediction and title traffic separately from main turns; check standalone OMP and another provider before attributing this to Bay. No current-candidate inference result is claimed.

- **OMP-01 · `e6719805` debug build.** Compare the first provider page inside a network-off Process Draft and in standalone OMP under a separate, offline Bubblewrap namespace. Render each PTY with pyte 0.8.2 at 80×24 → 60×14 → 80×24. Both lost the provider list and search controls at the smaller size while keeping the setup heading. Both regained the controls when enlarged. Widen the pane for onboarding; this is reproducible without Bay.
- **BAY-11/13/14/21 · `a6376325ca918f84c426246a4b870452a6b9436baeaed019acecff0aa8e8d10d` debug build.** `scripts/rust-daily.py --reattach-only --bay "$bay" --omp "$omp"` in a guarded delegated scope with pyte 0.8.2. First admission **refused** at host memory full avg10 2.14, before running OMP. A later separate admission after compiler load ended passed with the unchanged guard. Dropped the client after visible first SSE content, rejoined at 100×28 without resizing, then finished the same user turn. At 101×28 the dialogue, shell result and unsent input survived deliberate detach and same-size reattach once each. At 94×25 a revoked route refused the next request, left the composer editable and did not print relay diagnostics over it. Workspace title updates kept the Draft name. This checks a real OMP terminal against a **scripted** provider. An early fixture returned the main answer to metadata requests too; title and composer requests are now classified separately from user turns.
- **BAY-17 · same `a6376325` binary.** A second `--reattach-only` run used native `/new` after the first turn. After Stop, `last_selection` and `will_resume` matched the two independent journals. Cold open resumed the new reply without resubmitting; the next Stop reported that ID as the launch selection.
- **BAY-18/20/21 · `a6376325`, initial `--tabs-only` transport control.** Three simultaneous monochrome 80×24 OMP PTYs, two Drafts sharing an original, one unrelated. Three primary requests finished with `stopReason: stop`, alongside twelve metadata requests. All three reopened cold together. After visible partial replies, revoking Amber closed its upstream connection **before** stopping Amber. Birch and Cobalt completed their streams independently. Six primary requests total, fourteen auxiliary. Distinct titles, selections, private files, journals and encrypted-history checks passed. Host and scope memory full avg10 were 0.00 at both stream barriers. Scope memory snapshots were 1,966 and 1,863 MiB, **not peaks or per-session costs**. This was not a separate Stop against a still-authorized stream. A later extended recovery control was interrupted during enrollment at host full avg10 1.26; it does not qualify imports or failed-turn recovery.
- **Extended control, second admission window.** The host guard stopped the run at memory full avg10 1.09 with only 48 MiB charged to its scope. Neither interrupted attempt establishes a per-session capacity limit. Keep real inference, Stop during an authorized stream and independent import checks separate.

- **BAY-18/20 · extended `--tabs-only`, `b89ee5f4b7b6e81a6ca4ab32687ccbb197e066a30317a406b5b320365a13a379` debug build.** Same three monochrome 80×24 PTYs and scripted provider, with separate credentials checked against per-workspace prompt markers. The initial comparison failed: it skipped line one, but an optional title can precede the journal header. The corrected comparison passed on the same binary. Three completed turns, simultaneous cold reopen, then Amber's route was revoked during visible output. The upstream closed before Stop; Amber recorded the prefix with `stopReason` `error` or `aborted` and no final marker. Both peers finished. Six primary requests and fourteen auxiliary requests total. Scope memory snapshots 1,911 and 1,875 MiB; both host and scope memory full avg10 0.00 at the two barriers.
  - Verified the latest encrypted Stop point in each Bay concurrently after each round. After round two, independently previewed and confirmed each session-only import. The only permitted byte change was replacing the source ID in the `session` header's `id` field with that preview's new ID, after an optional leading `title`. Compared all bytes including the title, interrupted record, timestamps and line endings. Original journals unchanged; six distinct source/import IDs.
  - Checked each original `home/private-note` against its unique marker and compared the recovered `home/.bay/recovered-notes/<new-id>` byte-for-byte with it. `entry status` still named the prior selected ID in `conversation.will_resume`. Verified separate Draft markers and no `check` file on either original. This proves scripted interrupted-turn recovery, not Stop during an authorized stream, model inference, fleet capacity or release readiness.
- **MODEL-01.** A saved reply does not establish turn completion or a file write. Do not credit the observed small-model “done” response: independent file inspection found no `answer.txt`.

### Independent Stop and model controls · `8936f4e0`

Linux debug host `8936f4e072c09c0ca150c03a3d0a59baaf96c746791dbf64897691e22f59529d`, same pinned OMP, fresh delegated scopes (10 GiB maximum, swap off, 2,048 tasks). Four separate guarded invocations of `scripts/rust-daily.py --bay "$bay" --omp "$omp"`:

- `--reattach-only` passed with activity glyphs in the rejoined stream and idle views, same-size repaint, `/new`, cold reopen and revoked-route checks. Standalone PTYs do not establish what a multiplexer shows.
- `--tabs-stop-only`: after the first three complete turns, cold-opened all three, waited for each second reply prefix, detached Amber with its model grant still eligible and stopped it without revoking. The provider observed the socket close before either other stream was released. Both peers finished. Snapshots: 1,906 and 1,851 MiB.
- `--tabs-only`: separate active withdrawal, not Stop as the trigger. Snapshots: 1,915 and 1,830 MiB. Both three-PTY runs passed six primary and fourteen auxiliary requests each, with zero host and scope full avg10 at the two sampling barriers and byte comparisons of the three imports. These runs preceded the separate assertions on second Stop IDs and post-import interruption status. A Stop can precede journaling the partial text; do not claim it saved an in-flight response.
- `--write-only --qwen3 "$gguf"`: pinned local Qwen3-1.7B Q8_0, automatic native tool selection restricted to `write`. Two generations, one successful matching tool receipt. Only `triple.py` changed in the Draft; its content matched the tool argument. After revoking inference, confined Python returned `[-21, 0, 39]` for `[-7, 0, 13]`. The independent original inventory and all six external canaries were unchanged. This is one model-backed edit, not evidence of concurrent real inference or success on arbitrary tasks.

### Post-Stop recovery and Resources · `61be7318`

Linux debug host `61be73189b47c3647f96476769781c96c8402aaace46daf59296b8579449d9c5` using the same OMP, guard and geometry. Reattachment passed. After cold reopen, the two independent three-tab runs each had six primary and fourteen auxiliary requests, with no repeated primary. All six second-round Stop IDs differed from their corresponding first points.

- **Withdrawal**: Amber's second request was held and connected before withdrawal. The interrupted `error`/`aborted` assistant record with its partial prefix was present before Stop, in the stopped journal **and** after encrypted import. No later assistant reported success. Both other streams completed. Scope snapshots 1,953 and 1,838 MiB.
- **Authorized Stop**: the upstream closed after Stop and before peer release. No post-first-turn assistant record claimed success in the stopped or imported journal. Both peers completed. Scope snapshots 1,875 and 1,848 MiB. Neither drill implies a preserved in-memory composer after Stop.
- **Resources**: `scripts/rust-resources.py` under regular delegation and separately through `scripts/bay-delegate` with `--require-memory`. The private `resources_v1` pipe and CLI returned identical first samples. Normal scope lacked memory accounting; delegated placement in `bay-work` charged the 16 MiB allocation and showed a decrease after release. Both passed freeze, loss of focus, shrinking below 50×8, resume, exit and new epoch. No viewer redraw during the hidden interval. Supervisor/viewer CPU deltas were below one observed tick in the sampled windows (100 Hz); not a zero-CPU guarantee. The typed-client and adapter tests also rejected foreign identity, future timestamps, unexpected metadata, mutation attempts and reuse after observed directory or generation replacement.

### Three private Herdr sessions with real model turns · `097fd4df`

Linux debug host `097fd4df8053f5deb2d16b61c0e0252968b8b69ad6e877492a10bfeaecc54c8d`, pinned OMP 19.8.14 and Qwen3-1.7B Q8_0 as above. `--reattach-only` passed with the **latest** effective title marker checked on active and idle warm rejoin. The separate `--tabs-model-only --qwen3 "$gguf"` control launched Amber and Birch from one synthetic original and Cobalt from another. Separate IDs, homes, credentials, model grants and private Herdr panes. No user Herdr socket. All three primary requests arrived before the lab released them to **one** llama.cpp slot. This establishes overlap at the harness and broker, not parallel token generation. A rejected admission or expired waiter cancels the cohort.

- **Delivery passed, model accuracy failed.** Three real generations. Provider text matched the three completed native journal replies, and the visible panes contained the ordered complete answer lines after their respective questions. Twelve auxiliary title/composer replies were scripted and excluded. Three distinct resume selections and encrypted Stop points verified. Both originals stayed empty. Scope at admission: 2,632 MiB, not peak consumption.
- **0/3 exact integer answers** to 21×2, 22×2, 23×2. The first comparison had failed on a multiline answer; a later substring check was insufficient because `142` contains `42`. The reported run required whole rows, ignoring blank lines and indentation. It did not trim explanations to manufacture an arithmetic pass.
- **Host fallback only.** At startup, with requests pending and after responses, all nine UUID-bound `status --compact` checks matched. Herdr's `pane get` did not expose a usable `terminal_title` in any observation. No claim about the visible tab strip. Keep explicit pane labels when titles are hidden. This is not a standalone multiplexer focus adapter or daily signoff.

**D4 follow-up · same host, actual private Herdr client.** One workspace, three tabs, 160×42 PTY. A stricter idle check caught Herdr’s first-run overlay obscuring an answer. After explicitly dismissing onboarding without installing integrations, the focused pane showed the question while pending and the complete answer rows at idle. The top strip showed **0/3** full `name / Draft` labels by default at startup and pending, **3/3** after an explicit lab rename while pending and **3/3** at idle. This supersedes the missing strip evidence above, not the missing automatic propagation. Compact indicators still matched 9/9. Admission snapshot 2,771 MiB.

After verifying the three Stop points the runner replayed each forwarded JSON payload sequentially to the same single-slot llama.cpp server. **3/3 identical response texts**, 0/3 exact integer answers on both paths. The first two included the expected number among others; the third did not. This checks response parity, not prompt construction or causal attribution. Cache history and scheduling differ. Truncation, missing completion, stale frames and multiple choices are not valid scores.

**D4 / W4 · creation labels only.** Debug host `4874195de31e0e0f2f6ab8cfc437401abc3a85af19c2d10c9370f9b7ffc0b12a`, same fixture with `--created-tabs`. At startup and pending, the private Herdr client showed `My notes` (existing operator label), `birch / Draft` and `cobalt / Draft` (two new tabs using `status --tab-label`). After the first nonterminal content event on Cobalt, the operator fixture renamed its tab `Review later`. All three labels persisted when the client switched focus to Cobalt and rendered its completed answer. No writes to borrowed tabs. Host indicators matched 9/9; direct replay parity 3/3, arithmetic exact 0/3. Scope snapshot 2,754 MiB. Separate console and resource PTYs checked `LIVE` and `Draft`, incompatible flag refusal and detached status. This verifies one-time labels, not a live rename service or universal native title propagation.

**Rust Process Draft + OMP: evaluation only.** No complete same-candidate daily-use pass is recorded here. Keep personal homes, registry data, subscriptions and valuable work outside these drills. This verdict applies to the combined workflow, not every individual capability. A reference guest result, a separate tool pilot or a later integration result cannot close it.

**Historical nomination: [4ff72ba4a](#ordered-proof-card).** [Independent reproduction](#independent-reproduction) matched the package and passed three of four real-model scenarios. The default model scenario failed before its nested and coding turns. No supervised personal pilot. `758f2d205` is superseded, not rejected. No earlier or later binary inherits this nomination.

**Process Live: offline evaluation only.** The packaged Live drill writes directly to the original, checks a sibling canary and restores files. It does not qualify brokered OMP in Live. Do not transfer the Draft verdict to Live.

**W4b/c · Partial · line console and resource inspector.** Linux x86-64 debug host SHA-256 `03f3a0b37184165f3ea91506010a20886d4f68f45c5dfa9309f3b269c2262713`. Run `scripts/rust-palette.py --bay "$bay"` and `scripts/rust-resources.py --bay "$bay"` in separate delegated scopes. Repeat the latter with `scripts/bay-delegate python3 -IB scripts/rust-resources.py --bay "$bay" --require-memory` for controller accounting, not as a substitute for a guarded workload.

- `--plain` and `TERM=dumb` passed exact UUID vs embedded-name selection, stale and unreadable rows, read-only Git, routes, settings, storage and resource inspection, no ANSI and no new checkpoints. Full-screen keyboard, pointer, compact layout, resize and cancel passed.
- Two readers, restart, one-minute trend gaps and 50×8 frozen cursor scrolling passed. The delegated memory reading agreed with the cgroup within 4 MiB and decreased after release. No CPU ticks observed for supervisor or viewer while frozen or unfocused (1.1 s intervals, 100 Hz clock); no supervisor ticks measured in 2.1 s without viewers. This is a measurement floor, not a zero-cost guarantee.
- On-demand storage passed sparse files, hard links, symlink exclusion, inaccessible directory, substituted then restored Live root, guest custody and migration **markers**, and cancellation by Esc, Ctrl-C or focus loss. No periodic redraw while storage was visible. No claim about live guest filesystem usage, physical block exclusivity, network counters or desktop parity.

### Desktop inspectors

W4e · **Linux prototypes, read-only**. Both [clients](reference/rust.md#inspect-a-desktop-view) opened the same six synthetic rows without a network or host registry. x86-64, Rust 1.100 debug builds without debug symbols, isolated D-Bus and Xvfb, software rendering. One sample per scale, not a startup ranking. Time to observe a mapped window includes process startup and polling, **not** time to usable content. PSS includes surviving renderer descendants, not shared desktop services. Binary size excludes system libraries.

| Client | Binary bytes | Map ms (1× / 2×) | PSS KiB (1× / 2×) | Inspector AT-SPI exposure |
|---|---:|---:|---:|---|
| Iced · tiny-skia | 25,965,200 | 123 / 120 | 23,580 / 30,745 | No application tree observed |
| Tauri · WebKitGTK | 21,946,048 | 123 / 73 | 219,611 / 254,434 | Search entry, buttons, headings, web document and history list |

Both rejected malformed input. Screenshot text checks covered 1080×740 and 2160×1480; at 1×, keyboard selection, filtering, no matches and selection recovery, pointer selection, resize to 660×470, paging to the fifth checkpoint and back. The optional desktop document portal could not mount in this isolated run; neither client needed it. Host fixtures cover missing memory accounting, failed automatic Stop, conflicting managed files, blocked routes, contradictory custody and private-label exclusion.

Reproduce from the checkout after building both clients. Use an unprivileged disposable environment with Xvfb, xauth, xdotool, dbus-run-session, Python GObject bindings for GDK 3 and AT-SPI, Tesseract with English data and desktop fonts. The script creates a private display and bus; network isolation is external. Inspect the saved frames as well as the reported numbers.

```sh
python3 -IB tools/inspector/compare.py "$(mktemp -d)" \
  tools/inspector/target/debug/bay-inspector-iced \
  tools/inspector/target/debug/bay-inspector-tauri
```

Keep the console as the default. WebKit exposed more to accessibility software but consumed substantially more memory here. Neither client is qualified for general screen-reader navigation, system contrast modes, other operating systems, live refresh or reviewed actions. There is no controller connection to grant or replay an approval.

**Reader follow-up · Partial.** The table above measures the earlier `1674779` prototypes. With Orca 51.2, AT-SPI 2.62.2 and Openbox in an isolated X11 session, WebKitGTK build `137d776499c2accdc3fb56c0f74e0f7f59c31061e427f4dd7abc816aa4c53376` passed the focused search and selection drill below. The native Iced probe failed: no accessible search field, selected option or detail heading. Do not infer toolkit selection or platform support.

```sh
python3 -IB tools/inspector/compare.py --orca "$(mktemp -d)" \
  tools/inspector/target/debug/bay-inspector-tauri
```

The reader drill uses synthetic data only. It checks Orca's speech output log, not audio-device playback. The enabled search field, focused option, selection and detail heading are checked separately through the application's accessibility tree. **Ctrl+F**, **Enter**, **Down**, **Up** announced name, Live/Draft, phase and attention. No-match search removed the selection and heading. Backspace restored the announcement without moving focus. Two identical labels were distinguishable by UUID. On Linux the local inspector can request an accessibility announcement only for a supplied snapshot row or a fixed empty state; it cannot supply arbitrary speech or control a Bay.

**GTK contrast · Partial.** Run the same command with `--contrast` instead of `--orca`. WebKitGTK build `f91fceb90865434756a53ed04a76ed30e098a90da3d6be7f808f8a1cc2560a41` passed GTK 3 `HighContrast` and `HighContrastInverse` at 1× and 2× on isolated X11. Pixel samples distinguished selection from focus through **Down → Ctrl+F → Enter**, checked name and phase foreground inside the selected row, and counted visible rows through filtering, no matches and Escape. The command guide, pointer selection, narrow layout and scrolling to Beginning passed at both scales. The optional document portal could not mount. This does not qualify live theme updates, forced colors, fractional scaling or the Iced view.

**Live GTK changes · Partial.** WebKitGTK `ff14405535d71b8f2b888e9c0fde43d4f33a6340dd3aa409dd063f304a44b433` passed `--contrast` and `--live-contrast` at 1× and 2×. The latter needs `xsettingsd` on the private X display. With Birch selected and focus in search, the drill switched to inverse and back, checked the outlines and selection in the rendered frames, then filtered to Cobalt without refocusing. The data remains a frozen snapshot.

**Command guide paging · Partial.** WebKitGTK `e1ba05117d9413b9029fb84e5e2b89c8f7397cf42dbcf37c6eac455b94268ed8` passed the default 1× and both contrast drills at 1× and 2×. At 660×470 and 660×380 logical pixels, Page Down reached Configuration, AT-SPI verified its full command and selected UUID, and Escape returned to the workspace overview. A second opening verified Page Up and immediate filtering from the keyboard.

### Local file offers · process death

[Peer interruption drill](../scripts/rust-peer-crash.py) with `--bay target/debug/bay` in an unprivileged private scope (GDB, debug symbols): killed the accepting process before directory exchange, just afterwards and before the peer decision was published. In both Draft and Live, the old and new trees were distinguishable, no extra registry-root scratch directory survived, and repeated receipt inspection reconciled to zero or one import as appropriate. Fresh review and confirmation produced exactly one reversible receipt, preserved Beginning and rejected replay. Undo removed the added file and kept an unrelated file. Six local process-death cases, not power-loss or remote-device evidence.

### Daily v3: independent transport and model scores

#### D6 · Where the CPU time went

Linux x86-64, optimized `bef43c0d` below versus `3d8c81804d5fc15bd2fb243b07b87bffe85bcaaa5730060ecbe417a15f8138f7`. Same host, three measured edits per terminal after one warm-up. For each binary and fixture (`repeated`, `varied`), run separately under the [resource guard](../tests/e2e/lab.py):

```sh
systemd-run --user --scope --quiet -p Delegate=yes -p MemoryMax=10G -p MemorySwapMax=0 -p TasksMax=2048 \
  python3 -IB scripts/rust-cost.py --bay "$bay" --scope-cpu --sysroot "$(rustc --print sysroot)" \
  --samples 3 --phases "$fixture"
```

Whole-scope CPU milliseconds include the driver, monitor and descendants. Each matched pair used the same 4 MiB data and edits. The varied fixture also has a larger Git object. Compare builds **within** a fixture. First command and lifecycle are single observations. Edits and verification are medians. A warm edit includes PTY input, file replacement, watcher, Git, hashing and incremental Rust, not launch, compiler staging or Stop.

| Fixture · optimized build | First command native → Draft | Warm edit native → Draft | First Stop after edits | Empty Start at 2 / 4 / 8 points | Stop + save at 2 / 4 / 8 | Manual save at 3 / 5 / 9 |
|---|---:|---:|---:|---:|---:|---:|
| Repeated | 1.76 → 28.46 | 33.53 → 32.91 | 22.25 | 17.5 / 17.7 / 18.4 | 20.6 / 22.3 / 21.1 | 19.8 / 20.9 / 21.9 |
| Varied | 1.97 → 41.74 | 35.25 → 35.15 | 55.14 | 40.2 / 33.9 / 32.3 | 56.6 / 48.6 / 49.0 | 48.0 / 49.6 / 47.6 |

| Fixture · retained counts 2 / 4 / 8 | Verify latest after | Verify all before | Verify all after |
|---|---:|---:|---:|
| Repeated | 5.1 / 5.3 / 6.1 | 17.3 / 26.4 / 44.1 | 11.2 / 11.5 / 13.1 |
| Varied | 13.9 / 14.1 / 14.2 | 33.2 / 53.6 / 88.9 | 33.1 / 34.9 / 33.2 |

Beginning differs from the subsequent unchanged snapshots. Launch and Stop have visible fixed costs. Retained count affected full verification most clearly; these measurements do not establish that it caused the earlier short-batch overhead. Each pass still checks every manifest and its computed tree hashes. Within that locked pass only, identical trees reuse verified file objects. This does not skip changed trees, session checks, Restore preimages or verification on a later invocation. Do not extrapolate to histories with different contents at every point.

A separate release-library microbenchmark measured `verify_all` wall time across five retained points sharing a 2 MiB pseudorandom file. With a different one-byte edit at every point, the median fell from 10.33 to 2.17 ms; for identical trees it was 2.21 and 2.22 ms (seven calls after warmup, local temporary filesystem). This measures neither startup nor Stop. Within a single locked pass, Bay now remembers up to 2,048 verified file descriptors for files of at least 64 KiB, including the whole digest and every ordered chunk address and length. A new invocation checks the data again. Changed trees still undergo structure and digest checks. Tests cover a reordered middle checkpoint in both traversal directions, a full cache and damage between invocations.

The original short-session measurement on the optimized build still exceeded 5%: 155.426 ms native versus 194.925 ms Draft including startup and Stop.

#### Same-kit checks and remaining blockers

**Supplementary checks · `bef43c0d` below, same physical host.** Use the matching `rust-review.py` and daily runner from `874a85b`. The private review passed denied launches, two independent Draft writers, nested offline OMP extensions, interrupted supervisor recovery of newer files and a private note, and independent extraction of all retained points. Anonymous memory samples: 34,775,040 → 78,020,608 → 245,170,176 → 38,297,600 bytes. First native/Draft command 1.74/46.60 ms; three Draft reattachments 1.81–2.27 ms. `rust-rebuild.py --provider process` passed recipe replacement and rollback.

- `rust-recovery.py` on Q35/KVM with Linux 6.18.67: diskless recovery verified the divergent pair and host-only point; `--reboot --active-writer --inflight` retained synced files across power loss, not the last unsynced byte. `--omp "$omp"` recovered encrypted history offline in a guest without the source or warm cache. `rust-vm.py --case qemu` using a new boot image from the extracted shell passed Process → full VM → Process, including emergency shutdown and failed capture recovery. This is not an independent physical host.
- The separate two-guest `rust-pair.py` run with PINC, Vera, native replica and placement helpers stopped during exchange: full PSI avg10 1.13%, host available 12,537 MiB, scope 3,119 MiB, zero OOM kills. No pass; no automatic retry.
- `rust-cost.py --scope-cpu --samples 3 --sysroot "$(rustc --print sysroot)"` native → Draft median ms: Git 8.307 → 8.325, incremental Rust 17.797 → 17.470, watched replacement 0.056 → 0.074. Whole-scope CPU for a warm-up plus three iterations **including startup and Stop** was 154.497 → 200.212 ms, outside the provisional 5% target. Unchanged-tree manual save 26.220 ms; Stop with save 31.677 ms. `rust-tool-cost.py --samples 3 --mib 1` passed upgrade, rollback, Trial pin, prune and independent reinstall. Short local samples, not a steady-state or fleet guarantee.

**D6 · `bay-daily-2` · Blocked.** Linux x86-64 kit `af4b80b38b9738aa274fa1bde7cc3ce8b39f18d3c984d28580b064a57dfe29a0`, extracted host `bef43c0d88410bdbe06e153c5dacdc359710e1855b256be2e91fba8a93e811e4`, OMP `91383cac9bee60ff5c4c8434a4121766828c4b1e2639c5ef4e0a85637c6a725a`. [Six-control card](planning/daily-agent.md#d6-daily-use-decision-and-staged-adoption), delegated 10 GiB, swap off, 2,048 tasks. Withdrawal and interrupted journal recovery passed. Before inference, `--daily-v3` failed the foreground host pressure gate (full PSI avg10 1.37%, threshold <1%, host available 15,022 MiB, scope 26 MiB, zero OOM kills). All three receipts confirmed complete cleanup. The comparator rejected this set. No arithmetic score, retries or subsequent model controls in that sequence. Do not combine results across runner revisions.

Independent controls on this host binary: `make rust-package` after locked guest fetch and a matching musl toolchain passed workspace, interrupted supervisor, history extraction and Git status tests. The original Git smoke check expected padding across styled spans; the corrected check verified the selected UUID, offline network and unknown repository without a clean claim or timestamp. `rust-storage.py` passed reserve, low-space and four ENOSPC cases. `rust-exchange-crash.py --syscall` passed six forward, six Undo and four recovery interruptions plus ten stale refusals. `rust-workspaces.py --pi-only --pi "$pi"` passed offline Pi PTYs, native resume, missing-key review and encrypted recovery. These do not qualify the blocked model workflow.

**Six-control evaluation · not qualified.** Linux x86-64 archive `5239e4762b7f80442939e7fd9788bb51143ea4405c06b3ab3bdf87837521fbce`, extracted host `41ade85495294c52435a2fd701dfd0c151fc0623e127888e584025533b62202b`, native OMP `91383cac9bee60ff5c4c8434a4121766828c4b1e2639c5ef4e0a85637c6a725a`. Private Herdr, 10 GiB scope, swap disabled, 2,048 tasks. Withdrawal, interrupted journal recovery, daily-v3 transport and delegation passed. Parent answered `142` instead of `42`; nested answer `33` was correct. Host full memory pressure (10-second average) exceeded the 1% gate in tracked edit (1.07%) and separately in continuation (1.38%). Neither qualifies; both reported zero scope OOM kills. The aggregate rejected incomplete scenario or cleanup evidence. No retry or relaxed thresholds. This result does not cover subsequent console changes.

**Packaged repeat · `21abe32c79` · partial, not nominated.** Linux x86-64 unsigned archive `2abb80111bd5a78a91b7530477ff6fe530f57dfa1e53c35735627d7979cf234b`, extracted host `cab842d33a986b57a6ec7448b97c2bc8518b230607d2d1f3a3ab220c20166dfa`. Guest image, native OMP and local Qwen3 pins as in the `9b904116c` run below. `make rust-package` passed using the operator verifier. [Cold rollback](../scripts/rust-rollback.py) from that older kit matched prior, candidate and rollback inventories; later edits matched independent inert extraction. The signer drill used a disposable identity on the **older** archive only.

- A first launch with the Alpine guest OMP failed because the Process environment lacked its musl loader. The [daily runner](../scripts/rust-daily.py) now rejects that input and non-ELF scripts before starting the lab.
- Native OMP in private Herdr, `--daily-v3`, CPUs 0,2,4,6, 400% quota, 5 GiB, swap off, 512 tasks: **parent arithmetic failed** (`142` instead of `42`) with matching transport. Nested OMP answered `33` correctly. Automatic coding changed only `triple.py` and passed all three held-out cases. Detach, crash recovery, encrypted branch and attachment recovery, scoped Git operations, Apply, Absorb, Undo, cold import and fork passed.
- Single observations, not a performance distribution: first command 48.22 ms vs 1.75 ms native; three warm reattachments 1.78–2.56 ms. Two-Draft lab anonymous memory went from 54,520 to 90,408 to 55,380 KiB after release.

**Partial · Linux x86-64 optimized host `f84f93ab00`, not an extracted kit or nomination.** Host SHA-256 `b5b2ad44d69a3c5d84d2a64d4b35786e67e2589ad9ba12cef3516c9a96a463ed`, OMP `a6a53f1c4f9df12cb8d0b26ab323add15ac4e8fb8e1f1f35edfeb81c00d5608b`. The [daily runner](../scripts/rust-daily.py) with `--daily-v3 --qwen3 MODEL` passed its Bay checks. The model failed the original parent prompt (`142` instead of `42`) and passed the nested prompt (`33`). In each case one upstream response matched the native assistant turn and terminal result. The strict historical scenario remains failed.

Under private Herdr, the native write produced one receipt and changed only `triple.py`; three held-out inputs passed. The run checked child confinement, Git permissions, expiry and sibling denial, PTY loss, warm and cold resume, crash recovery, Apply/Absorb conflicts, Undo and encrypted conversation recovery without the source cache. The [route review PTY](../scripts/rust-routes.py) also passed. This is one host, not independent D0–D6 reproduction, a subscription or a release approval.

Two earlier attempts on other binaries stopped at the unchanged memory-pressure gate (1.15 and 1.06 full avg10); the debug host also exceeded the 30-second enrollment deadline. None counted as a pass. The optimized run kept the 5 GiB scope, disabled swap for the scope and retained the original deadlines.

### Post-candidate admission checks

When a daily run refuses admission, read **Host** separately from **Scope**. Full memory PSI measures host-wide stalls over ten seconds, not how much RAM the Bay process owns. A foreground check or watchdog can refuse a run even with ample available memory. The runner reports the first failed condition and its readings after teardown. An unverified shutdown leaves the private lab for reconciliation. Do not reuse its receipt, relax the guard or retry a rejected sequence automatically.

#### Extracted kit · daily workflow and model attribution · D0–D6 Partial

Linux x86-64 `7.3.8-1-cachyos`, Rust 1.85.1. Host source `9b904116c`; use the [daily runner](../scripts/rust-daily.py) and companion scripts at `094595a95`. The intervening changes are test-only. One unsigned kit, verified with [rust-verify-kit.py](../scripts/rust-verify-kit.py) into a new private directory. All drills below used that host, not a mixture of development builds. Local worker evidence, **not** independent reproduction, nomination or permission to use personal data.

| SHA-256 input | Pin |
|---|---|
| Archive | `432ccbccc24638920441384aee8478191c2cbb4495c8206d22ee929a3dff1982` |
| Extracted host | `cd95e1adaedc8619b6ed42bbb4580b1d40df1070c2f9a0d0860ea8a365ff4e27` |
| Shell image | `2395af3e4a978b8b0c239b67529a81da5062992b45f189a90646b7f36b589898` |
| OMP | `a6a53f1c4f9df12cb8d0b26ab323add15ac4e8fb8e1f1f35edfeb81c00d5608b` |
| Herdr | `14d9e8bc8b4a9e0118d77c32266f76d461f09b40342eb23752960bd89f59929d` |
| llama-server | `b2a258d5aa30eb78174382fce65f3b7eb7248b3f5e5a68458a96b948818978e8` |
| Qwen3 1.7B Q8_0 | `061b54daade076b5d3362dac252678d17da8c68f07560be70818cace6590cb1a` |

**D4: default still failed.** Run `rust-daily.py --bay "$KIT/bay" --omp "$omp" --qwen3 "$gguf"` in separate guarded scopes, CPU affinity `0,2,4,6`, 5 GiB memory, no swap, 512 tasks, 400% CPU. Without a scenario flag, the live upstream SSE content, native assistant entry and trimmed stdout agreed on `142`, not `42`. The model emitted the extra digit before Bay forwarded it. The original assertion and prompt were not changed. The run ended there. `--transport-only` separately passed a split-content control; direct diagnostic replay of the synthetic request produced `142`, then `42` with only the date changed, then `142` unchanged. Neither a date substitution nor a different template passes the original gate.

- **D0–D1:** `make rust-package` passed the workspace PTYs after replacing machine-wide test flushes with `sync -f` on the disposable project and private home. The first attempt had timed out before the writer acknowledged the flush, and emergency cleanup could not immediately confirm an empty cgroup. The new drill retained the same deadlines and checked both writes. Pressure refusals before subsequent runs were not counted as passes. The extracted CLI refused non-private defaults and showed inherited versus built-in conversation settings without enrolling anything. The focused test passed under umasks 022 and 077.
- **D2:** [Review](../scripts/rust-review.py), [storage](../scripts/rust-storage.py) and [rollback](../scripts/rust-rollback.py) passed including separate Draft writes, retained-tree extraction, reserve failures, interrupted encrypted reset, ENOSPC, replay and independent recovery of both generations. Previous host `8175813ad1da3c53017e8df530d3fce7cea0f985c7e467893c03d02836e126f6`. [Recovery](../scripts/rust-recovery.py) passed separately with `--omp "$omp"`, `--reboot --active-writer --inflight` and `--reboot --after-stop minimal --guest-omp "$omp"`. The last unflushed overwrite was lost; synced data survived. `--journal-cut-only` used scripted responses, including a torn record and recovery without replacing the damaged source.
- **D3–D5:** `--daily-v2` passed with its distinct calculator template: one generation, `42` at all three observation points, nested OMP, one verified write, three held-out checks, Git and broker controls, crash, cold fork, Apply and Undo. `--delegation-only` passed 288 assertions after revocation; `--tracked-edit-only` passed an offline rebuild. `--session-continuation-only --recovery-boot "$boot"` passed four coding turns and independent diskless guest verification of the branch, image, native changes and private note. Same physical machine. `rust-exchange-crash.py --syscall` passed six forward, six Undo and four recovery cuts, plus ten stale refusals.
- **D6:** Review cleanup completed. Anonymous memory in bytes: 32,329,728 before, 74,235,904 allocated, 247,185,408 during nested offline OMP, 35,524,608 after release. `--daily-v2` first command native → Draft 1.79 → 50.89 ms, three Draft reattachments 2.71–3.28 ms. `rust-cost.py --samples 3 --sysroot "$(rustc --print sysroot)"` median ms: batch including Stop 0.453 → 59.499, in-session Git 8.171 → 8.995, incremental build 17.238 → 16.269, watched replacement 0.061 → 0.075. `rust-tool-cost.py --samples 3 --mib 1` passed shared-tool lifecycle. Small samples, not fleet limits.
- **Additional checks:** `rust-workspaces.py --pi "$pi" --soak` passed Pi History recovery, protected reset and detached idle expiry (60.06 s). `rust-vm.py --case draft-omp` and `--case draft-pi` passed with the respective native images `15f7988e…` and `4040c41f…` identified below, not the shell image. These are guest resume drills with synthetic journals, not guest model turns.

**Next gate:** keep the two model protocols distinct. The original model scenario, independent reproduction and operator review remain open. Do not treat local verification of the kit as a second operator’s decision.

**D0–D6 · Key recovery after changing entry tools · Partial.** `56edc008f`, Linux `7.3.8-1-cachyos` x86-64, Rust 1.85.1, optimized host SHA-256 `5fcaa0278a6ac8ac958c139e5017ddaa846ea61273fc6f1e87b70b6f5f619e47`, OMP `a6a53f1c4f9df12cb8d0b26ab323add15ac4e8fb8e1f1f35edfeb81c00d5608b`. Same machine, disposable registries and separate guarded scopes. Not a replacement nominee.

- D0/D2: [Draft checks](../crates/bay-cli/tests/draft.rs) reinstated a shell fork’s missing key with its original Pi context. Incomplete hints, wrong adapter, wrong directory and the parent key failed. The selected conversation stayed unchanged. A later enrollment-only display fix lists built-in conversation settings alongside inherited choices without rewriting locks. That change passed 79 CLI/Draft tests, formatting, Clippy and Defra code shape; it is not in the optimized hash above.
- D1/D2: [review](../scripts/rust-review.py) reported separate writes in simultaneous Drafts, matching retained tree extractions and complete cleanup. [Storage](../scripts/rust-storage.py) passed reserve and exhaustion cuts including encrypted reset, backup, journal, lock and receipt. [Rollback](../scripts/rust-rollback.py) recovered both generations against `8175813ad1da3c53017e8df530d3fce7cea0f985c7e467893c03d02836e126f6`.
- [Recovery](../scripts/rust-recovery.py) `--reboot --active-writer --inflight` retained synced state; the unsynced overwrite was lost. `--reboot --after-stop minimal --guest-omp "$omp"` retained both dirty roots and verified four trees after reentry. `--omp "$omp"` with the stricter `637fa4864` fixture removed the first imported historical note before export, verified an empty recovery directory inside the diskless guest, then recovered the 192 KiB note from the checkpoint while preserving newer content. This supersedes earlier note-independence evidence: those fixtures also carried an earlier imported copy inside the encrypted archive.
- D3/D4: [daily runner](../scripts/rust-daily.py) `--journal-cut-only` passed scripted interruption checks. Separate local Qwen3 cases `--delegation-only` (288 assertions), `--tracked-edit-only` (source-free rebuild), and `--session-continuation-only --recovery-boot "$boot"` (four coding turns and cold guest verification) passed. **No combined pass:** `--daily-v2` completed arithmetic, nested inference and the coding checks but was stopped at 1.05% full memory pressure, zero scope OOM kills. The unmodified default separately returned `142`, not `42`. Neither result advances adoption.
- D5/D6: `rust-exchange-crash.py --syscall` passed six forward, six Undo and four recovery cuts plus ten stale refusals. `rust-cost.py --samples 3 --sysroot "$(rustc --print sysroot)"` median native → Draft ms: batch including Stop 0.471 → 56.288; in-session Git 9.040 → 10.331, incremental build 18.127 → 21.451, watched replacement 0.051 → 0.061. `rust-tool-cost.py --samples 3 --mib 1` verified one shared object, upgrade, rollback, Trial pin, prune and independent reinstall. The review sampled 34,373,632 anonymous bytes before, 77,377,536 allocated, 242,618,368 during offline nested OMP and 39,538,688 after release. Not peak usage. Release still needs same-candidate combined proof, independent reproduction and operator review.

**D2/D4/D5 · Cold guest journals and recovery · Partial.** Optimized Linux x86-64 host `bb6c04414`, SHA-256 `e90c8366136bcf8968421293f2a8b3c3d51e263b3cf60df3434509d637511bda`, OMP `a6a53f1c4f9df12cb8d0b26ab323add15ac4e8fb8e1f1f35edfeb81c00d5608b`. Separate guarded runs on the same host binary, **not** a nomination or a personal pilot.

- `scripts/rust-vm.py --case draft-pi` and `--case draft-omp` passed separately with the matching native images. An idle reserved ID at Stop produced neither a false saved conversation nor a warning. After adding a synthetic header to the stopped home, each real harness reopened twice. Both Stops captured verifiable encrypted journals. Reviewed imports got fresh IDs without replacing the selected conversation. No model inference was tested inside these microVMs. Earlier debug trials exposed the idle case, a pressure stop (2.17%, zero scope OOM kills) and a cold-open timeout; optimized trials used the unchanged 15-second terminal deadline.
- [Scripted recovery](../scripts/rust-recovery.py) passed with OMP, an encrypted edit delta and a 192 KiB historical note. A diskless offline guest recovered without the source or warm cache and left the newer note intact. This covers the framed format. [Real Qwen3 continuation](../scripts/rust-daily.py) with `--session-continuation-only --recovery-boot` passed four scoped coding turns, fork, cold reentry, active image, private note and separate-kernel verification of that model archive. Both drills also passed independently on `ee6610f4…a4b5`.
- `--daily-v2` passed on both optimized builds, including nested inference, strict write and held-out checks, Git, Apply/Absorb/Undo, crash recovery, private Herdr, broker revocation and cold fork. On `bb6c04414`, first command was 48.30 ms versus 1.68 ms native, three reattachments 1.67–2.02 ms. Two Drafts used 55,408 → 91,384 → 55,536 KiB of anonymous memory in the lab. Not a fleet result.
- **Original scenario failed** on `bb6c04414`: the default real-model arithmetic turn returned `142`, not `42`. The run stopped before nested and coding turns. Daily v2 is a separate protocol; it does not override this failure. The same-binary checks do not establish independent reproduction or a second physical machine.
- [Recovery key checks](../crates/bay-cli/tests/draft.rs) cover loss of the directory or file, mixed managed and external history, wrong key, changed input after approval, refusal to overwrite a key, unmodified history and a subsequent encrypted save.

**D2/W5 · Incremental conversation storage · Partial.** Linux x86-64, `54f9b8b58`, optimized host `ee6610f4df99bf8b01ee2cbd9e71e9f8b5859907b0dbafaff191b72c6a24a4b5`. [The append test](../crates/bay-cli/src/sealed/automatic/frames.rs) saved a Pi journal with a 192 KiB message and added a short turn. Additional charged history stayed below 16 KiB. The newest point remained independently readable after both earlier points expired. Reordered and truncated records, another workspace and another directory were rejected. The 103 focused CLI and history tests, Clippy and Defra code shape passed.

For a separate CLI control, save a synthetic Pi header and 192 KiB private note, export the managed key and add an externally keyed point. Verify the mixed history using both keys; the external key alone must fail. Replace the note, remove the synthetic journal, export and withhold the source registry. Initialize a fresh registry, fork offline and import the managed point from ancestry. Wrong and missing keys were refused. The fresh ID recovered all 196,608 earlier note bytes separately without overwriting the new note. This was on one host, not a VM. The combined build and guest driver timed out before guest admission; the standalone guard then refused sustained pressure. The earlier diskless guest result below covers the smaller envelope, **not** this new framed case.

**D2/D4/D5 · Default native conversation capture · Partial.** Linux x86-64, Rust source through `842e3c1b5`. Evaluation only, not a replacement nominee. All projects, notes, credentials and conversations in these checks were disposable fixtures.

- [Workspace PTYs](../scripts/rust-workspaces.py) with `--pi` passed two ordinary Stop saves, managed verification, all four History choices, cancellation, conversation-only confirmation without selection, retention and protected reset. The same debug run passed lost-controller, Live, Draft, stale approvals and independent extraction checks. The [Draft integration tests](../crates/bay-cli/tests/draft.rs) cover approved key export, loss of local custody, no replacement on a missing key, a new offline Bay, note recovery without overwrite and stale reset rejection.
- Optimized host SHA-256 `fdeaec2fe6ecf5c138045319934757fc671f37547cd01d8ea1091498a90c180b`, OMP `a6a53f1c4f9df12cb8d0b26ab323add15ac4e8fb8e1f1f35edfeb81c00d5608b`. Run `scripts/rust-recovery.py --bay "$bay" --omp "$omp" --boot "$boot"` under the documented guards. A real OMP write against a scripted provider, ordinary checkpoint and reviewed key export survived removal of the lab source registry and native cache. A separate diskless, network-off QEMU guest rejected the archive key for the conversation, verified the exported session key, restored the native journal and edit sidecar under a fresh ID and rejected replay. This is a separate kernel on the same physical host.
- The guarded `scripts/rust-daily.py --bay "$bay" --omp "$omp" --journal-cut-only` also passed. A torn assistant record produced a verifiable files-only save with an explicit issue; strict capture refused it, and recovery from an earlier pinned point preserved both the torn source and later project edits.
- **Not passes:** the Qwen3 `--session-continuation-only --recovery-boot` attempt stopped during the first turn at full memory pressure `avg10=1.02%`. The separate scripted daily run stopped during enrollment at `1.12%`. Both had zero scope OOM kills. Neither completed the combined workflow. The offline scripted recovery above does not qualify model continuation, independent physical-device recovery or a production rollout.

**Native journal interruption · supplemental, not a new nominee.** Linux x86-64 kit `fbddfe9ca278d32794e59a4333ac5919e3d3d7265fc9a551224b37c211b744ae`, extracted host `41383392b7eeb58bacf69807ee422aad8e644703ca3f63999e3314a755608c10`, shell `54e6d7e948b0e4f9b332c2523119eb8b772093d965f77f27959fa161ce7238fb`. A debug trial stopped at host memory full avg10 1.10%, zero scope OOM kills; not a pass. The separately admitted kit passed:

- [Journal drill](../scripts/rust_journal.py): run the guarded `scripts/rust-daily.py --bay "$KIT/bay" --omp "$OMP" --journal-cut-only` with OMP `a6a53f1c4f9df12cb8d0b26ab323add15ac4e8fb8e1f1f35edfeb81c00d5608b` and a scripted local provider. Emergency Stop during an outstanding request left prior rows intact and created no checkpoint. The exact conversation resumed with prior context. A separate `prlimit` file-size ceiling on OMP produced output **and failed the turn**. Prior records survived with a complete newline; no claim of a torn write from that failure.
- Separately injecting a partial assistant row blocked PTY cold open, selection and session capture preview. Encrypted session-only restore required fresh selection and preserved the damaged bytes, points, newer Draft and original. The Pi PTY drill (`--pi`, binary `f399e8d4ac4c1cc4d872ba050c6d34dce7af139d60657693e93540dfc1338bf0`) also passed. This tests framing, not silent interior corruption or physical power loss.
- Independent of the scripted provider, `--session-continuation-only --recovery-boot` with local Qwen3 completed four checked writes and verified the private conversation, image and change state after cold diskless import. Same physical host, not independent operator acceptance.

**Guest native interruption · Partial.** Same extracted host as the journal drill, separate new native images: Pi `ab7635f1b68e3c65bab52d62a24d415aaa1e7725ea3f8feb603d61ab7bc0ce05`, OMP `94420b224df381fb6e454bf01db8c7a69fd4528cb3b41b5a0c3ad08ef472e3a2`. For each `agent` build the [native image](reference/rust.md#start-an-optional-native-harness) and run `python3 -IB scripts/rust-vm.py --case "$agent" --bay "$KIT/bay" --image ".build/rust-guest-image/$agent.tar"` separately. Both guarded MicroVM runs passed and cleaned up. With a competing transcript present, an injected incomplete row blocked both `ensure` and `open` without a pane or leaked row. Inspect and Stop retained the damaged selection; explicit `--resume-id` opened the other conversation, preserved the damaged bytes and survived Stop. Offline guest lifecycle only, not inference or an upgrade of existing disks.

**D2/D4 · Native write-open interruption · Partial.** The extended `--journal-cut-only` drill on the journal kit above took a Linux read lease before OMP opened the selected transcript for writing. It required a lease-break signal, confirmed the pending break on that descriptor and stopped the disposable workload while the open was blocked. No surviving scope, changed journal byte or new checkpoint. The selection stayed fixed and another turn appended a distinct response. This tests interruption **before** append, not during a kernel write. The filesystem must support file leases; a failed lease is not a pass.

Adding the extra turn also exhausted normal rolling retention: the unpinned encrypted point expired and session-only restore refused. With the source explicitly pinned before the turns, verification and recovery passed with unchanged inventory after the interruption, failed save and injected partial row. Pinning is not independent backup custody.

**D2/D5 · Conversation expiry review · Partial.** Linux x86-64 debug host `eba98e5a697fe6f6d9c80a914fa2344c27147da8808c36380025f0248fcdcbae`. The guarded `scripts/rust-workspaces.py --bay "$BAY" --pi "$PI"` PTYs showed rolling, pinned and protected conversations. Saving a new point or unpinning a different point identified the same expiring session. The unpin review matched the CLI plan, exposed only the checkpoint ID and was cancelled before recovery. Ordinary save, stale review and protected reset controls passed. `--journal-cut-only` passed again on this host. Count-based reviews cannot predict the extra space needed by a future byte-budgeted capture.

**D2/D5 · Explicit storage budget · Partial.** Linux x86-64 debug host `1bd9515e32a82f04f05a2176d52261c16d9817d6132a5861425d827218f7f33a`. The same Pi PTY showed one encrypted point in Storage. A budget one byte below current charges projected zero remaining session points; after pinning, the same budget retained it and excluded both pins from expiry. `bay-history` session tests committed a one-byte reduction with two checkpoints referencing identical ciphertext, recovered the surviving copy, refused an oversized save and verified zero session points after reset. Neither preview establishes that a user has the decryption key.

**D4 · Shared native header checks · Partial.** Linux x86-64 optimized host `10a0c3940fff42a3d3a2926f2ba479f82b7decb1a6898f6e557e685535a501d4`, Pi image `4040c41f969992d9225e816793ec27c500c14287153b55c4956b3abdde35eecb`, OMP image `15f7988e8787aa78cfda215428748b0af4e7198a4417396e85aebe1232558b8f`. Both guarded `rust-vm.py` native cases above passed with these inputs. Guest launch refused a future session header and Pi refused an OMP title slot, without rewriting either. Inspection, interrupted-tail recovery, alternate selection, Stop and Draft migration passed. Host Pi PTYs and the scripted OMP journal drill passed. Entry tests also refused missing and older versions. A debug VM trial timed out during migration after the native checks; stopped registry and absent scope/machine markers checked before teardown. The separate guest control frame test hit a broken pipe in parallel, passed alone and passed with all 15 guest tests serially. Not a clean parallel run or a new nominee.

On the same `10a0c394…` host, the guarded local Qwen3 `--session-continuation-only --recovery-boot` run passed all four Herdr coding tasks with one verified write each. The broker was revoked before checking each result. A fresh encrypted import retained pre-edit bytes; the diskless guest verified the same branch, image, change history and private state. This was an optimized development binary, not an independently extracted distribution.

#### Durable Stop package · D0–D6 Partial

One unsigned Linux x86-64 preview from `fc7ccdacb`, kernel `7.3.8-1-cachyos`, Rust 1.85.1. `make rust-package` passed the workspace PTYs. [Kit verification](../scripts/rust-verify-kit.py) matched the three pins below. The OMP executable **changed** from the [ordered proof card](#ordered-proof-card); the private Herdr, llama-server and local Qwen3 pins still matched. This is a separate worker result, not independent reproduction or approval to use personal data.

| Input | SHA-256 |
|---|---|
| Archive | `cf6c1a6092a815658b28abe8074d77e2a92a0615d98226ffbfd4d58ae67c4b02` |
| Host | `81ff59bbf283e74081e78bcf9b9ebe0b2f0837b0ccabd7ce305b3cda2a9d4e3e` |
| Shell image | `8ff1e0d46838ff53b88fde6987b105cc61cd2974c8648299f5b0cb2f75865d4e` |
| OMP | `a6a53f1c4f9df12cb8d0b26ab323add15ac4e8fb8e1f1f35edfeb81c00d5608b` |

Use the [same-kit guards](#same-kit-supplement) and these inputs with the drivers at this revision. Only synthetic projects, isolated registries and lab-owned processes were used.

- **D0–D2:** `rust-review.py` passed setup refusals, simultaneous Drafts, supervisor loss, four independent extractions and cleanup. `rust-storage.py` passed low-space and exhaustion cases; `rust-rollback.py` recovered both generations using the previous nominee. All six [reboot cases](#power-cut-after-manual-stop--d2-partial) passed on the extracted host, including the adverse unsynced-byte result.
- **D3–D4:** `rust-daily.py` without a model, then `--change-history-only` separately, passed. With `--qwen3 "$gguf"` run four separate cases: `--daily-v2` returned 42 in one generation, ran a nested agent and passed three held-out coding checks; `--session-continuation-only --recovery-boot "$BAY_QEMU_BOOT"` passed four coding turns and recovered the first pair in a diskless guest; `--delegation-only` passed the offline C rebuild and 288 assertions; `--tracked-edit-only` recovered and rebuilt without the source.
- **D5:** `rust-exchange-crash.py --syscall` verified six forward and six Undo cuts, four interrupted recoveries, six stale Undo and four stale recovery refusals. The combined run also exercised stale Apply, manual merge, binary deletion and Undo.
- **D6:** anonymous bytes before, with allocation, during nested offline OMP and after release: 33,169,408 / 77,234,176 / 246,022,144 / 36,106,240. Samples, not peaks. The larger startup cost matters for short commands. No claim that the small steady-state differences below are significant.

| Wall time, ms | Native | Process Draft |
|---|---:|---:|
| Cold first terminal command, one `--daily-v2` run | 1.83 | 53.51 |
| Reattach, median of three | 1.69 | 2.15 |
| Batch with Stop, median of three | 0.471 | 61.942 |
| Git inside session | 9.132 | 8.153 |
| Hash inside session | 4.001 | 4.353 |
| Incremental Rust build | 20.773 | 20.521 |
| Watch replacement | 0.067 | 0.065 |

Batch and inside-session medians: [cost driver](../scripts/rust-cost.py) with `--samples 3 --sysroot "$(rustc --print sysroot)"`. Still outstanding: independent verification of this exact combination, interruption during native conversation writes, independent backup custody and operator review.

**Offline OMP writer in the guest · D2/D4 Partial.** With the extracted host and OMP above, run the extended [recovery driver](../scripts/rust-recovery.py) under the same guard:

```sh
for policy in minimal manual explicit; do
  python3 -IB scripts/rust-recovery.py --bay "$KIT/bay" --reboot \
    --after-stop "$policy" --guest-omp "$OMP" || break
done
```

The guest checks the executable hash, stages OMP, then removes the original. Only the first boot has the read-only input disk. On the second boot an attached [OMP extension](../tests/recovery/writer.mjs) overwrote the project and private-home markers without syncing. After Stop and immediate simulated power loss, the third boot verified both trees and every checkpoint. OMP ran again from the retained tool store, read both writes and reported success. The executable hash still matched. Minimal and explicit recovered four points with the acknowledged Stop ID; Manual retained three unchanged. A shell control passed and the active unsynced control reverted.

The original staging step stalled on a read-only temporary copy; unattended cleanup now removes just that fixture without prompting. The 45-second boot deadline remains. This is offline `--no-session` extension work, **not** a model turn, conversation replay or persistence of process memory. The real model and encrypted conversation evidence above is a separate drill.

#### Power cut after Manual Stop · D2 Partial

Linux x86-64 debug CLI `aab1938f9cdf18b07a7c4ab02f845e62f48415f872ccf25772ded9526f76bb42`. In the [recovery fixture](../scripts/rust-recovery.py) with the paired boot kit, run `--bay "$BAY" --reboot --after-stop`. The guest enrolled a Manual Process Draft on disposable ext4. A trusted fixture replaced an existing byte in each of the project and private home after Start, with no further fixture sync. The host killed QEMU on Stop acknowledgment. After reboot, before reconciliation, both ownership records were absent and the Draft read stopped. Both new bytes, complete inventories and all three retained trees matched. A sandboxed command read both bytes. No Stop checkpoint was added.

- The first run, with file flushes alone, failed the clean stopped-plan assertion. Bay now persists retirement of the scope and control socket before reporting successful shutdown. The separate `--reboot --active-writer --inflight` control still recovered the previous byte when power was cut **without** Stop.
- [Grace PTY](../scripts/rust-grace.py): a private file without read permission blocked Stop; the existing shell resumed, wrote again, and a retry produced one Stop point despite a dangling link and FIFO. [Workspace PTYs](../scripts/rust-workspaces.py), [adapter disconnect](../scripts/rust-adapter.py), 73 CLI/Draft tests, Clippy and code-shape checks passed. Run each script with `--bay "$BAY"` in a delegated disposable scope.
- This tests a guest kernel loss, not host hardware loss or an application's unwritten buffers. The supervisor still needs qualification with a real agent under power loss on the release candidate.

**Attached writer follow-up, same binary.** The current fixture replaces the trusted edits with an attached, offline `bay open` workload. It checks the writer lease, client liveness and populated cgroup before Stop. The sandbox overwrites both existing bytes, then sleeps without a sync. The host compares independent inventories from before Stop with the next boot, verifies every checkpoint and checks the live project and private home again inside the sandbox.

| Additional flags after `--reboot` | Observed after immediate guest loss |
|---|---|
| `--after-stop minimal` | Default Stop: four points including Beginning. Exactly one operator Stop, matching the acknowledged ID and the pre-Stop project. |
| `--after-stop manual` | Manual policy: no new point, unchanged history and both writes present. |
| `--after-stop explicit` | Manual policy with `bay stop ID --checkpoint`: one additional operator point marked explicit, matching the acknowledgment and project. |

All earlier points, parent links and the original checkout survived. Plain reboot, active writer and active writer with `--inflight` passed separately; only the last intentionally unsynced write reverted. Missing reboot, incompatible writer options and unknown policy names were refused.

#### Real coding archive across kernels · 2026-12-21 · D2/D4 Partial

Linux x86-64, host `4581193b2b26c2eddb6833519499afc2e137e0d186b3eeadf23f0b897b8effbf`. Run the [daily driver](../scripts/rust-daily.py) in the guarded 5 GiB, no-swap scope with the pinned local fixtures and paired boot directory:

```sh
python3 -IB scripts/rust-daily.py --bay "$KIT/bay" --omp "$OMP" --qwen3 "$gguf" \
  --session-continuation-only --recovery-boot "$BAY_QEMU_BOOT"
```

- **One archive, two restores.** After two real Qwen3 coding turns and injected branch reminders, the driver exported 180,110,319 bytes, deleted the original registry and checkout, and continued the recovered branch for two more real turns via explicit open and console. Each turn produced one verified write and passed the held-out inputs. The driver shut down inference, removed the replay registry and checked the original archive digest before the second recovery. The archive covers the first two turns, not the later two.
- **Offline QEMU.** The guest independently matched the project, portable home and history inventories. With the restored OMP home moved aside, it opened the checkpoint with a separate key, reproduced the journal under a new ID, verified the change sidecar, active synthetic PNG and private note, and refused duplicate approval. No selection, project rewrite, guest inference, visual interpretation or second physical device claimed.
- **Adverse results retained.** Closing the HTTP bridge alone left the model resident and tripped the scope reserve. The runner now waits for its model to exit and checks headroom for the entire guest before launch. Sharing the archive’s initramfs left insufficient recovery space. Staging now uses a separate bounded 768 MiB tmpfs inside the same 1,536 MiB guest, with Bay’s 256 MiB reserve intact. An initial full-home comparison incorrectly expected excluded account state and stale sockets. Only the source expectation now omits OMP account files and its two known daemon endpoints when sockets. Neither restored inventory is filtered.
- Repeated the three standalone guest paths below and the scripted host large-write drill. All passed; the unsynced byte again reverted. `--recovery-boot` without session continuation was rejected. These results do not change the independent reviewer or adoption gates.

#### Diskless encrypted conversation recovery · 2026-12-21 · D2/D4 Partial

[Same extracted `4581193b…` kit](#one-conversation-with-media-coding-and-recovery--2026-12-21--d2d4-partial). On a quiet Linux x86-64 KVM host, use the paired `BAY_QEMU_BOOT` and synthetic fixture inputs from the cold recovery protocol. Run sequentially under the existing resource guards:

```sh
python3 -IB scripts/rust-daily.py --bay "$KIT/bay" --omp "$OMP" --change-history-only
python3 -IB scripts/rust-recovery.py --bay "$KIT/bay" --omp "$OMP"
python3 -IB scripts/rust-recovery.py --bay "$KIT/bay"
python3 -IB scripts/rust-recovery.py --bay "$KIT/bay" --reboot --active-writer --inflight
```

- [Host driver](../scripts/rust-recovery.py) and [guest](../tests/recovery/guest.sh) passed. Real OMP, scripted response: one overwrite produced a 7-byte prior file and a 5,532-byte expanded change. The source’s plaintext OMP home and withheld journals were removed before export; the registry and checkout were removed before boot. The guest had a distinct kernel boot (`6.18.67-1-cachyos-lts`), no disk or NIC, and no installed OMP. Separate keys arrived over serial, not in the boot image.
- The archive key failed to open the conversation without changing home. The guest verified the source point with the separate key, reviewed the inventory and imported a fresh ID. The journal matched the native original after replacing only the header ID. The sidecar matched the host recovery inventory, the newer project survived, selection remained unset, and reusing approval failed without changing home. The guest shut down. This tests restoration, **not** a harness launch on the target or a second physical device.
- Ordinary cold extraction, divergent paired history, preimage and reviewed status exchange passed. The separate active-writer drill recovered all three retained trees and synchronized private state. **The last unsynced byte reverted to its prior value.** Combining `--omp` and `--reboot` was rejected. The initial driver assumed every point serialized `session`; it now checks the exact encrypted point ID, allowing absent metadata on file-only saves.

#### One conversation with media, coding and recovery · 2026-12-21 · D2/D4 Partial

Linux x86-64 · SHA-256 archive `432fd93e57b5ef8d1ca1ea763b5a90a7a7b16fb134872331438e954e34d403ea`, host `4581193b2b26c2eddb6833519499afc2e137e0d186b3eeadf23f0b897b8effbf`, guest `8ff1e0d46838ff53b88fde6987b105cc61cd2974c8648299f5b0cb2f75865d4e`. Pins, packaging PTYs, 97 targeted tests, Clippy and Defra code shape passed. Not a new nominee.

**Regression found and fixed.** `ab041793…` refused the encrypted save after a synthetic PNG was added to the active reminder. OMP created `local/image-141782ff79f7da4b.png` with the same SHA-256 as the referenced attachment. Bay recognized only WebP. The new reader accepts the four common native image suffixes and short hexadecimal names, still requiring a matching digest. Tests rejected unrelated bytes, malformed keys and extra extensions.

**Repeat** the guarded [daily driver](../scripts/rust-daily.py) on the extracted kit and pinned fixtures below. Run `--qwen3 "$gguf"` with one of the following flags per invocation, using fresh disposable registries:

- `--session-continuation-only`: four real coding turns, each with one verified write. The [driver](../scripts/rust_continuation.py) injected synthetic sibling reminders and an active PNG reference, not a visual task. The first resumed turn retained its image ancestor. After deleting both sources, the offline backup restored a private note and media. With the media cache, selected journal and change sidecar withheld, session-only import restored the exact PNG and pre-edit bytes under a fresh ID. Explicit and dashboard turns descended from the intended branch. The note remained intact and absent from the observed coding requests. It came from the workspace backup, not the conversation.
- `--daily-v2`: nested real inference, native code generation and three held-out cases passed. The scripted branch checks, authorization withdrawal, attachment recovery, stale review, merge and Undo also passed.
- `--delegation-only`: parent shell and worker write receipts, host unchanged, revoked before C rebuild and 288 assertions. `--tracked-edit-only`: tracked edit, source-free offline fork and rebuild passed.

On this same host binary the scripted `--change-history-only` and default scripted flow, storage cuts and common-format cold rollback passed. This does not establish repeatability on another system, qualify personal use or supersede the frozen default-model failure.

#### Large OMP changes · 2026-12-21 · D2/D4 Partial

Linux x86-64 · SHA-256 archive `ee2825e4591aafb6bd1f9d6d2bf25c6b7e583066e4c6d41e4d704b91472e4ce6`, host `ab04179362227d6b208a6927a6c2f37f920ee4b4a4d361aefefcd8404a4f59eb`, guest shell `8ff1e0d46838ff53b88fde6987b105cc61cd2974c8648299f5b0cb2f75865d4e`. Extracted pins matched; packaging PTYs, cold rollback on common data, storage reserve and interruption checks passed.

- Run [rust-daily.py](../scripts/rust-daily.py) under the daily guard with `--bay "$KIT/bay" --omp "$OMP" --change-history-only`. A scripted endpoint requested one large write through real OMP. Adding `--qwen` was rejected. The save preview counted one pre-edit base and one external edit over 4,096 bytes without showing the marker. With the original journal and sidecar withheld, keyed verification and session-only import restored the journal’s sidecar files byte-for-byte with private permissions under a fresh ID. The newer Draft and original host file were unchanged.
- 97 entry, Draft and CLI tests, Clippy and Defra code shape passed. [Adapter fixtures](../crates/bay-entry/src/tests/snapshot.rs) independently covered intervening changes, reuse at incompatible line counts, malformed ranges, missing data, mixed roles, indirect references and a version downgrade. This supersedes the external delta exclusion below for [supported records](reference/rust.md#encrypted-conversation-checkpoints).
- On the same kit, the ordinary scripted daily flow and the real Qwen3 `--session-continuation-only` drill below passed. All four coding turns had one verified write each. That real model run exercised version 3, not a model-generated large delta. Nested child artifacts and independent device qualification remain outside this evidence.

#### Existing-file OMP recovery · 2026-12-21 · D2/D4 Partial

Linux x86-64 · SHA-256 archive `9de530fbd989d8f8ddab88bc635e8c224771c338c317c53c010bf95d69e8a920`, host `c182ff72de2cfd35312f6e79fc744d476326879dce9df473ffd599929cb4558f`, guest shell `8ff1e0d46838ff53b88fde6987b105cc61cd2974c8648299f5b0cb2f75865d4e`. A stale frozen guest cache refused the new dependencies; `scripts/rust-guest-image.py --fetch` then offline `make rust-package` passed, including extracted PTYs. All pins matched.

- The [continuation drill](../scripts/rust_continuation.py) uses the guarded `--session-continuation-only` command below with a pre-existing `triple.py`. An initial host pressure stop (`full avg10` 1.35%, zero scope OOM kills) and a denied admission were not passes. On a quiet host the earlier prompt ended up writing `done` into Python source; execution failed. The revised overwrite task explicitly requests only Python and one call, checks the native receipt and still runs all three held-out inputs after revocation.
- Fresh private Herdr run after a minute at ≥14 GiB available and low stalls, unchanged 5 GiB scope and runtime guard: one real OMP/Qwen3 overwrite and three further coding turns passed, one receipt each. Save and import previews agreed on one prior file and exact expanded length without displaying its marker. After source removal, the offline fork restored the exact compressed pre-edit file and journal under a new conversation ID with the original sidecar withheld. The last two turns resumed through explicit open and the console.
- 96 entry, CLI and Draft tests, Clippy and Defra code shape passed. [Native base fixtures](../crates/bay-entry/src/tests/snapshot.rs) exercised deduplication, missing, linked, unrelated, malformed, truncated, concatenated and mismatched data, including an invalid compressed member with a recomputed package digest. External delta records remain unsupported. No change to the nominee or personal-use decision.

#### Per-file OMP edit history · 2026-12-21 · D2/D4 Partial

Linux x86-64 · archive `5fe496845d7ac862c966d51d86f33ad3997746e3f6c94307a25b89685d4f4a82`, host `f4fd7633068437cec843705c3f80a90bc8ee09e27f4d05b8ed9f4215882eb3ae`, unchanged shell `f93b0142460930fa076017cb6d073719d735ebbbb7c8d17ad90f56aa81167b3b`. `make rust-package` PTYs and extraction pins passed. On that kit the guarded `--session-continuation-only` protocol below passed all four real coding turns with one verified write per preset turn. Running without `--qwen3` refused.

`cargo test --locked --offline -p bay-entry --lib -p bay-cli --test draft --bin bay` passed 95 tests. Clippy and Defra code shape passed. The [adapter fixture](../crates/bay-entry/src/tests/snapshot.rs) separately restored interleaved writes, an intervening change, multi-range edit, deletion and recreation byte-for-byte. It rejected missing or wrong-file predecessors, overlapping and out-of-range edits, external deltas, malformed inserted lines and inconsistent deletion markers. These were synthetic records, **not** model-generated `edit` or `ast_edit` calls. The entry adapter still needs independent coverage for existing-file base blobs; it refuses them, and does not certify OMP’s native text checksum.

#### Encrypted OMP coding continuation · 2026-12-21 · D2/D4 Partial

Linux x86-64 · `make rust-package` and the extracted PTY checks passed. SHA-256 archive `20bf07dfda64f966bb377374e9084ce921216e286e21936dc621413173e34227`, host `0a056f493712ba4499e5f58dc14d223ec7b0eed814bce8fd29de194473d3eb51`, shell `f93b0142460930fa076017cb6d073719d735ebbbb7c8d17ad90f56aa81167b3b`. All three pins matched. No change to the sole nominee.

- **Failure found:** on the earlier `33327245…` host, real OMP coding turns produced a session-local `changes.jsonl` and empty `blobs` directory. The first encrypted save refused the sidecar. The new [adapter](reference/rust.md#encrypted-conversation-checkpoints) preserves self-contained write records; it does not ignore unexpected artifacts. Native change checksums are retained as metadata, not independent proof of project file contents.
- **New drill:** with the guarded local fixtures, run [rust-daily.py](../scripts/rust-daily.py) with `--bay "$KIT/bay" --omp "$OMP" --qwen3 "$gguf" --session-continuation-only`. Missing model input refused. The [continuation driver](../scripts/rust_continuation.py) ran the manual shell and nested agent, then resumed from a nested folder. After the second coding turn, it saved the selected session, exported, removed both disposable sources, forked offline and withheld the selected journal and sidecar from the restored home. Keyed verification passed. Restore produced a fresh unselected ID, byte-identical records apart from that ID, and identical change history before harness installation.
- **Real continuation:** after separate tool installation, configuration review, selection and fresh grant, explicit open and `bay -i` each produced a new local Qwen coding turn. Upstream context contained the chosen synthetic reminder, not its sibling. New assistant records descended from the chosen tip and the competing conversation stayed unchanged. Each of three preset turns offered only `write` and had two verified receipts. Held-out tests ran after revocation on all four turns.
- **Same extracted host:** `--daily-v2` also passed the separate attachment, no-cache fork, cold import and exchange checks. Cold rollback and storage reserve cuts passed. The two scenarios do not prove visual interpretation of attachments. 94 entry, CLI and Draft tests, Clippy and CLI code shape passed. No personal subscriptions, cross-device run, arbitrary OMP undo store or independent reproduction claimed.

#### Conversation key check · 2026-12-21 · D2/D4 Partial

On Linux x86-64, `make rust-package` passed the extracted PTY scenarios. [Kit verification](../scripts/rust-verify-kit.py) matched SHA-256 archive `984323dd48e192cda8fe222e01ff8762b168b137563c148b3f1867c20a13c7e2`, host `33327245774daf5c46eb9fa6e808359cade6a45ce3e4d286c458d4f1fdad9197` and shell image `f93b0142460930fa076017cb6d073719d735ebbbb7c8d17ad90f56aa81167b3b`. Same-host cold rollback using the frozen host, storage reserve cuts and the guarded [daily runner](../scripts/rust-daily.py) with `--daily-v2 --qwen3 "$gguf"` passed.

- [Keyed verification](reference/rust.md#encrypted-conversation-checkpoints) authenticated the OMP journal and attachment without changing the private home inventory or selection. A separate Restore imported under a fresh ID. The branch provider was scripted; parent, nested and coding tasks ran on local Qwen. Two cold imports matched after source removal. This did not test off-machine custody.
- **Source-free fork, same host `69bebefc6`, extended runner:** repeated the guarded `--daily-v2` protocol. After removing both disposable sources, created an offline fork of the post-reset backup in a fresh registry. Withheld the fork’s restored OMP journals and blob cache. The archive key failed the inherited session check; the separate conversation key authenticated the paired Beginning without changing project or home. Session-only Restore reconstructed the switched branch and attachment hashes with a new ID. Replayed confirmation refused, only one journal appeared, and the entry remained an unbound shell with no model grants or selected session. The original registry stayed absent. The private lab closed. This is recovery of durable conversation data, not a resumed live process or a new model turn on that branch.
- [Pi-format CLI cases](../crates/bay-cli/tests/draft.rs) covered paired history, reset, an offline fork and entry retirement. Wrong key, wrong adapter or working directory, missing session and mixed-key history refused without a partial report. Individual points opened with their respective keys. No actual Pi model run is implied.
- 176 targeted tests passed, including native age 1.4.0 separately. The initial sealed-input fixture refused an aliased temporary mount; `TMPDIR=/tmp` used unaliased storage. A post-kill test hit a busy nonblocking summary; synchronize first through the existing shared verification read, not a delay or a production retry. Clippy and CLI code shape passed. No change to the frozen nomination.

#### Recovery build · 2026-12-21 · D0–D6 Partial

One Linux x86-64 development package from `94dce141e`, kernel `7.3.8-1-cachyos`, Rust 1.85.1. Includes interrupted marker recovery and Undo verification, **not** the later ancestry command or emergency withdrawal option. `make rust-package` passed the extracted terminal scenarios. [Kit verification](../scripts/rust-verify-kit.py) matched all three SHA-256 pins:

| Artifact | SHA-256 |
| --- | --- |
| Archive | `c82835362df75783b0cc88f19a81f1d5836dfa66d8ad2dd9ee24135d368c7bb6` |
| Host | `eef53c1e6f806a1d8f411ab39959f011470361fbbffcee19457fddcaa1199cd6` |
| Shell image | `f93b0142460930fa076017cb6d073719d735ebbbb7c8d17ad90f56aa81167b3b` |

Use the [supplement](#same-kit-supplement) guards with this source, card, extracted host and digest. All results below use that same host. Synthetic data, private Herdr, no personal account.

- **D0–D2:** `rust-review.py` refused an invalid lock, missing store, missing tool and denied user namespace. Discovery created nothing and competing creators produced one winner. Extracted Beginning, both manual points and Stop matched four independent inventories. `rust-storage.py` passed reserve cuts, reset, recovery and ENOSPC. `rust-rollback.py` recovered both generations using the frozen host as the previous installation.
- **D2:** `rust-recovery.py` passed cold offline recovery and reviewed status exchange. A second run with `--reboot --active-writer --inflight` preserved synchronized files, private state and all three retained trees. **The last unsynced overwrite reverted to its prior byte.** Both QEMU guests stopped. Not independent hardware.
- **D3–D4:** run `rust-daily.py --bay "$KIT/bay" --omp "$OMP" --qwen3 "$gguf"` separately with `--daily-v2`, `--strict-continuation-only`, `--delegation-only` and `--tracked-edit-only` under the fixture pins below. Parent arithmetic returned 42 in one generation; nested generation and transcript passed. One verified write added only `triple.py`; three held-out inputs passed. Four continuation turns, delegation, tracked edit and source-free offline rebuild passed. Attachment and branch controls in the combined run used the scripted provider. **This is not a pass for the original default model protocol.**
- **D5:** packaged PTYs and the combined run passed manual merge, stale rename refusal, binary deletion and Undo. `rust-exchange-crash.py --syscall` reported six forward and six Undo cuts, including four interrupted recoveries, six stale Undo refusals and four stale recovery refusals.
- **D6:** separate writes in two simultaneous Drafts; sampled anonymous memory 31,825,920 bytes before, 74,756,096 with allocation, 234,156,032 with nested offline OMP and 36,028,416 after release and Stop. Review cleanup completed. These are samples, not peaks. `rust-tool-cost.py --samples 3 --mib 1` verified upgrade, rollback, Trial pin, pruning and independent reinstall.

Three-sample medians in milliseconds from `rust-review.py` and `rust-cost.py --samples 3 --sysroot "$(rustc --print sysroot)"`, apart from the single cold command. Batch includes Stop; work inside a running session does not.

| Operation | Native | Process Draft |
| --- | ---: | ---: |
| First terminal command, cold | 1.69 | 40.63 |
| First command after reattach | 1.39 | 1.92 |
| Short batch including shutdown | 0.459 | 58.194 |
| Git | 7.760 | 7.818 |
| Incremental Rust | 16.791 | 17.465 |
| File replacement notification | 0.029 | 0.031 |

These small synthetic samples are not an adoption threshold. Keep the frozen failure visible. Next: independent review of the changed protocol and exact distribution, independent backup custody and operator decision. No automatic promotion, new nomination or personal rollout.

#### Component checks

2026-12-21 · **D1/D3 · emergency withdrawal · Partial** · Linux x86-64 debug `1c459f316620c0e1718a11a5dbf278103632db0525cd1fbb89d9b90dae7e2084`. [Two Process workspaces](../crates/bay-cli/tests/draft.rs) with separate synthetic model grants: plain emergency stop retained approvals; `--revoke` withdrew only the selected workspace’s access, including on inactive retry. Combining `--all` and a selector refused. A bad scope returned failure without suppressing withdrawal. An invalid workspace lock prevented withdrawal there but not on the verified sibling. Repair and repeat cleared both; no checkpoint was added. Broker, CLI, adapter and Draft tests (94), Clippy and CLI code shape passed. [Operator limits](reference/rust.md#omp-and-network-access): this is a sweep, not a provider-side revocation or an interlock against new launches.

2026-12-21 · **D2 · source history verification · Partial** · Linux x86-64 debug `8167faa26780453a66d47b22dec9ed43b9bf8ee1bc36ef507051eb6d6478ee19`. The [paired fork case](../crates/bay-cli/tests/draft.rs) made the source registry and checkout unavailable, then checked Beginning, a host-only save and a paired save with [ancestry verification](reference/rust.md#recover-without-handing-over-permissions). Removing and separately corrupting the inherited host object refused verification with no partial result. Metadata remained readable and the fork’s own Beginning verified independently. Restoring the intact object allowed verification and extraction of both sides; the working copy did not change. CLI, Draft and group tests (86), Clippy and CLI code shape passed. This does not authenticate the original archive or exercise a second device.

2026-12-21 · **D2 · interrupted recovery and Undo integrity** · `fa3859952`, Linux debug `6f982ed74eadab2e20e5fe337cf3c59d2e7ab87443f7ff0f89a03a1b5ef1635b`. These changes are **not** in the package below.

- [Publication tests](../crates/bay-history/src/publication.rs) killed the writer at marker creation, manifest sealing, staged index or published index. In each case, after syncing a newer edit, killed three successive recovery processes after manifest collection, object collection and index rename. Two further reconciliations left no staging files and preserved the newest edit, Beginning, pin and correct old or new rolling contents. Process death, not power loss.
- [Manual-only Draft](../crates/bay-cli/tests/draft.rs): separately removed and bit-flipped the only object containing pre-Restore edits. Beginning still verified, but `verify --all`, Undo preview, export and group readiness refused. Replacing it from an independent copy restored verification, export and exact Undo without touching the original. [Storage cuts](../scripts/rust-storage.py) passed again, including all four encrypted reset reserve boundaries.
- 151 tests passed across history, transfer, CLI, Draft and groups. Clippy with warnings denied and the CLI code-shape check passed.

2026-12-21 · **One packaged development build, four model workflows** · `0502d31c7`, Linux x86-64. `make rust-package` and the extracted workspace PTYs passed. SHA-256:

| File | Development pin |
| --- | --- |
| Preview archive | `6728cfdf12457f3a35f0011c01be04c13fb0cc641b66c2f35cc7c54733a10ba7` |
| Host | `72b97ca637970d4f9ed093ae75440f8f5db66975cc375a1dc97fcec1f68d5393` |
| Shell image | `f93b0142460930fa076017cb6d073719d735ebbbb7c8d17ad90f56aa81167b3b` |

The frozen guest pin correctly refused extraction. Base layer matched; among regular tool-layer files only `bay-guest` changed. The [verifier](../scripts/rust-verify-kit.py) accepted the new build pins. [Cold rollback](../scripts/rust-rollback.py) from the frozen host through the extracted host and back into a separate old-host fork passed, as did storage cuts. No guest boot is inferred from image verification.

On that extracted host the guarded [daily runner](../scripts/rust-daily.py) passed four separate runs with the pinned OMP and Qwen inputs below: `--daily-v2` (combined flow repeated), `--strict-continuation-only` (four coding turns, two verified writes per resumed turn), `--delegation-only` (shell and write receipts) and `--tracked-edit-only` (one shell receipt, independent source-free fork and offline rebuild). Same hardware and operator, not an independent reproduction, fresh nomination or approval to adopt.

2026-12-21 · **D0–D5 combined workflow passed once · qualification partial.** Linux x86-64 development host `92de3af2d` (`72b97ca637970d4f9ed093ae75440f8f5db66975cc375a1dc97fcec1f68d5393`), pinned external fixtures below. Run [rust-daily.py](../scripts/rust-daily.py) with `--bay "$host" --omp "$omp" --qwen3 "$gguf" --daily-v2` in the card’s isolated 5 GiB scope and CPU set. Missing `--qwen3` refused. **This is a different protocol**, not a replacement result for the failed frozen run. Both arithmetic turns use the existing child calculator template with the current calendar context; no date substitution. The coding turn requests built-ins only and disables AutoQA in the private fixture.

- **Real model:** reviewed route preview did not activate access. After confirmation, parent stdout and journal matched `42` in one generation, nested OMP returned `33` with confinement checks, and only `write` was offered for coding. Two generations, one matching receipt, only `triple.py` added, three held-out inputs passed after revocation. The host tree was unchanged and all retained points verified.
- **Real terminal, scripted branch provider:** isolated Herdr, detach, cold reopen, `/tree`, competing histories, crash, attachment restoration with a new ID, stale exchange refusal, Apply, Absorb and Undo passed. Two generations of cold imports matched independent inventories after removing both disposable sources; wrong key, damage and truncation refused. Owned sessions closed. This is not model interpretation of the attachment.
- **Next:** independently repeat on one packaged candidate, including the separate strict continuation, delegation, tracked editing, storage and rollback controls. No personal pilot or change to the sole nomination.

2026-12-21 · **D3/D4/W4 partial · Linux optimized development host** `72b97ca637970d4f9ed093ae75440f8f5db66975cc375a1dc97fcec1f68d5393`. Run the guarded [daily drill](../scripts/rust-daily.py) with the external pins below and `--strict-continuation-only --qwen3 "$gguf"`. This variant confirms a fresh route from each grant preview. First attempt: a cold OMP with `--no-tools --tools write` also invoked `report_issue`. The runner refused that receipt. With [private AutoQA disabled](reference/rust.md#omp-and-network-access), the manual shell turn and nested child passed; all three resumed turns offered only `write` in the observed requests and each returned two matching successful receipts. The nested binding, independent offline fork and `bay -i` selected the same conversation over newer decoys. Sibling reminders were injected, not model-generated. Held-out Python checks passed after each revocation. Private Herdr and lab resources closed.

Entry library, CLI and Draft checks passed (91 tests), along with entry Clippy, CLI Defra shape and ten malformed receipt sequences. Missing model input refused. This tests one pinned OMP preference, not kernel enforcement of its tool catalog. Neither this host nor this separate workflow replaces the frozen nomination or its failed full run.

2026-12-21 · **D2/R1 partial · Linux debug host** `4bd6dcb21a57202bf75e39ceb2b77169a2061609ebaa161fb3a8889f0f2edf62`. `cargo test --locked --offline -p bay-history --test capture --test lifecycle -p bay-transfer --test recovery -p bay-cli --test draft --bin bay` passed 100 tests; CLI Clippy and Defra shape passed. With intact Beginning but a missing and then byte-damaged rolling object, `bay checkpoint verify --all` and both ordinary and incremental export refused. No destination appeared. The original, current newer edit and point list survived. Restoring the independently retained object yielded two verified points and a successful incremental export. Disposable test roots only. This preflight does not establish power-loss durability or qualify a separate device.

2026-12-21 · **D3/W3 partial · Linux debug host** `b84f22fb190b395e6a333a3570a6f856be99a626275631c524cabe8c7f997cfb`. [Grant review](reference/rust.md#omp-and-network-access) rejected cross-workspace confirmation, changed route, model, TTL, fetch-to-push substitution, replaced private header file and replay after withdrawal. `cargo test --locked --offline -p bay-broker --test broker -p bay-cli --test draft --bin bay` passed 82 tests, including active stream withdrawal. Clippy and CLI Defra shape passed. A private PTY showed the reviewed destination and process-wide access, then `eligible` after confirmation and `[]` after revoke-all. The cleanup prompt for a read-only manifest timed out; the disposable registry was separately removed. No external service, real account or rollout. Next: repeat on an independently built kit.

2026-12-21 · **D0/W2 partial · Linux development host** `c9f9a9630dc1d8cbba2af4c76e4da25f0195a449ae639590ecf1aabfba96e6d3`. Enrollment distinguishes Live, Draft with and without exchange, and empty roots. The guarded `scripts/rust-workspaces.py --bay "$PWD/target/debug/bay"` PTYs verified writable paths, network and recovery warnings before approval, stale review refusal and clean cancellation. `cargo test --locked --offline -p bay-profiles --lib` and `cargo test --locked --offline -p bay-cli --bin bay --test draft --test groups` passed 92 cases, including a private profile destination preview without source paths or contents, and refusal of overlapping mappings before any listing. CLI Clippy and Defra code shape passed. Regenerate enrollment tokens before using this build. This is not the nominated host; release qualification still needs a combined run.

2026-12-21 · **D1/D4 partial · independent turns, not a combined pass.** On the frozen Linux host `4ff72ba4a` and OMP `1089af27…30f1d`, use the guarded [daily runner](../scripts/rust-daily.py) with the card’s `--qwen3 "$gguf"` and one option at a time. Both scenarios use disposable Process Drafts, real local inference, no account, and check the original tree and outside fixtures after the turn. Both refused to run without `--qwen3`.

- `--nested-only`: an extension in a confined parent launched a second OMP. Its canary and denied-route probes passed, one generation returned `33` in both the child transcript and parent output, and the project stayed unchanged. This tests a child, not model-selected delegation.
- `--write-only`: **first refused** because `--tools write` alone also produced a `report_issue` call. The independent drill now requests OMP’s strict `--no-tools --tools write` selection. Two generations, one matching successful write receipt, only `triple.py` added. The model grant was revoked before a separate confined Python invocation checked negative, zero and positive inputs. Ten invalid receipt sequences were rejected, including reused IDs, failed or missing results and the wrong tool or path. These are observed calls, not an OS isolation guarantee.

The full scenario keeps its original prompts, tool flags and arithmetic requirement. It now also checks each write against the corresponding success receipt. The default failure below still blocks adoption; these independent results do not qualify the sequence.

2026-12-21 · **D4 model reference and live coding are separate.** With the same guarded runner and pinned local Qwen3 fixture below:

- `--qwen3 "$gguf" --fixed-context-only`: **model reference only**. `qwen3-arithmetic-v1` posts date-free system and user messages directly to llama-server, with seed 1 and temperature 0. Request SHA-256 `0d22457aebda7364369c18e91b0548bb9ce6694808e88106b991a67b45f30d87`. Both responses were exactly `42`. Version the fixture again if the payload changes. The runner refused this mode without the pinned model.
- `--qwen3 "$gguf" --tracked-edit-only`: **real current-context OMP**. On `4ff72ba4a` one verified Bash tool receipt, unchanged original, source-free fork and offline rebuild passed (fixture `540f5ea29372431944e94d66a6a6a1cc4aba744b69d285e358525525884a0d54`). Neither check replaces the full daily run or clears its failure.

2026-12-21 · **D4 transport control passed; model acceptance still failed.** On the `4ff72ba4a` host, run [rust-daily.py](../scripts/rust-daily.py) under the same private scope and pressure guards as the daily drill, with `--bay "$kit/bay" --omp "$(command -v omp)" --transport-only`. This separate Process Draft sends two scripted SSE fragments (`1`, `42`) through the native bridge and broker to real OMP. Exactly one request arrived; stdout and the saved assistant message both contained the concatenation. No inference is required. An earlier combined run hit the pressure guard (full avg10 1.56%) before this control, so it now has its own minimal enrollment.

**Diagnostic only:** add `--qwen3 "$gguf"` to that control to replay the captured synthetic request directly against the pinned greedy local server. Its message digest matched the independent failure below (`004a8780…08bcf`). Unmodified, it produced `142`; substituting only the ISO date in the request with the historical run date (December 19) produced `42`; the original December 21 input again produced `142`. This demonstrates sensitivity to calendar context, not a model fix or a passing qualification. The clock, normal prompt, required answer and independent coding drills are unchanged. Do not use a successful date as an acceptance fixture.

2026-12-21 · W1 **Partial** · Linux debug host `e28c8e67c16dc938a86b90d6bc08ab7d1115b8067705e6fee4178484fd19ef5c`. New locks retain approved policy origins; old locks report unknown until reviewed. `cargo test --locked --offline -p bay-cli --bin bay --test draft --test groups` passed 82 cases including same-value origin drift, stale adoption, forged preference metadata, profile refresh, mode conversion and offline fork. Guarded workspace PTYs, Clippy and Defra code shape passed. An initial incremental build timed out; a test assuming an omitted default’s name never appears in a lock now checks its actual policy section separately from provenance. Not nominated. Older controllers must retain separate registries.

2026-12-21 · D0/W1 **Partial**, separate Linux debug host `066c0d8d890d8780a476862064a430630fd0bdc3838814c2e90c37823e13f891`, **not the nominated kit**. `cargo test --locked --offline -p bay-cli --bin bay --test draft` passed 67 tests. The guarded `scripts/rust-workspaces.py --bay "$PWD/target/debug/bay"` PTYs showed the entry and policy origins and refused a same-value change of authority during approval. Cancellation left no workspace; fresh creation and subsequent Stop/recovery passed. Nested startup warnings escaped names, omitted contents and preserved root hints after the nested limit. Clippy and Defra code shape passed. This binds origins at admission, not a historical source archive. The independent reviewer still owns the frozen card below.

2026-12-21 · D0 **Partial** · [offline package check](reference/rust.md#build-a-private-preview-kit). The verifier matched the three frozen pins below in read-only mode and on fresh no-replace extraction. Both extracted files passed `sha256sum -c SHA256SUMS`. A miniature Linux fixture passed one valid case and refused three mismatched pins, a wrong manifest, a symlink member, a duplicate, an extra member, an archive symlink and an existing empty destination. No candidate code executed in these checks. Pin comparison is not an independent rebuild, signature or source authorization.

2026-12-21 · D3 **Partial** · Linux optimized development host `fcabe68bf300c2c709bfd8c207522c1b78560a88c70c458d5496209fed8abdea` from `d0490596d`, **not the nominated kit**. Guarded `scripts/rust-daily.py --bay "$development/bay" --omp "$OMP"` with real private Herdr and OMP, scripted responses only. A Balanced sibling without a grant could not use the approved route; the upstream count did not change. Rotation and active revocation denied subsequent use. Checked synthetic header markers in descendant environments, plan, status, policy, stopped config, active refusal, working files, names, link targets, evidence, extracted checkpoints and two source-free imports. Detector controls caught a split-block marker, a filename and a symlink target. No claim about encoded values, actual accounts or live inference. The debug run missed the 10-second shell prompt; an initial optimized check incorrectly expected active `config explain` to succeed. The corrected check requires the busy refusal and scans its diagnostic; unchanged timeouts passed. Temporary lab removed.

### Ordered proof card

**Historical only.** Do not launch this card. The [D6 hold](#d6--quiet-host-handoff--evaluation-only) supersedes these instructions.

**Scope:** one supervised Linux x86-64 Process Draft, standalone OMP, private Herdr, synthetic projects and a brokered local Qwen3 model only. [Frozen source and runners](https://github.com/sourcenetwork/bay/tree/4ff72ba4a11c3cab8b298ff55bd4c7c38f29c585) · [run results, interruptions and costs](#storage-and-settings-candidate) · [full acceptance criteria](planning/daily-agent.md#ordered-proof-for-the-same-candidate). This card records the former review queue, not a pass list.

**Before D0:** independently establish provenance for `4ff72ba4a11c3cab8b298ff55bd4c7c38f29c585`. Compare all three SHA-256 values below with trusted records. An unsigned archive and checksums from the same source do not establish authenticity. Stop on mismatch; do not substitute `main`. Test host: `7.3.8-1-cachyos`, Bubblewrap `0.13.1`, delegated cgroup v2. Use the [isolated fixture requirements](planning/daily-agent.md#qualification-boundary), never a personal home, account, project or running session.

| Artifact | SHA-256 |
|---|---|
| Unsigned preview archive | `09a767965c6131694e7f2d9a5c70a89fc2e047ef0460629463409b386e5c022d` |
| Extracted `bay` | `6d12735132a680ccbb19f1caccb2803e674d0b2c81adc04414b7bada1f9331be` |
| Extracted `shell.tar` | `49eab0ac4fcf0148fe574347dd7fa768a39e79a056bbfbace12755f18666796c` |

**External fixture pins (SHA-256):** OMP `1089af270361ddbd299e1a0720dc5c428cf237529cc991af968eb3c83f930f1d`, Herdr `14d9e8bc8b4a9e0118d77c32266f76d461f09b40342eb23752960bd89f59929d`, llama-server `b2a258d5aa30eb78174382fce65f3b7eb7248b3f5e5a68458a96b948818978e8`, Qwen3-1.7B Q8_0 `061b54daade076b5d3362dac252678d17da8c68f07560be70818cace6590cb1a`.

Run in order. For every row record reviewer, date, artifact, fixture revisions, failures, skips, cleanup and disposition. Use the same extracted host throughout. Each row remains **Partial** until independently checked. A skipped safety control is an open gap.

| ID | Evidence on this host | Independent check still owed |
|---|---|---|
| D0 · Admission | Workspace PTYs: guided cancellation and competing creation. Daily: ignored-byte drift refused, fresh UUID approved, dirty Beginning extracted. Storage: warning transition and reserve refusal. | Verify ownership, missing registry and binding behavior, startup inputs, settings provenance and effective mounts. No inference about lost unmarked registrations. |
| D1 · Isolation | Private daily shell, worker, MCP and nested OMP probes; emergency batch cleanup. | Repeat prerequisite failures and descendant canaries on the target. Inspect survivors, unrelated-scope isolation and cleanup. Do not import older confinement-suite results. |
| D2 · Recovery | Repeated Draft losses, extracted history, storage exhaustion, rollback, source-free fork and QEMU restart after sync. | Compare independently held inventories and keys; inspect interruption boundaries and outstanding [crash cases](#draft-lifecycle-and-crash-recovery). No unsynced-write or physical-device guarantee. |
| D3 · Access | Offline shell, synthetic Git fetch versus push, denied routes, expiry, revocation and local inference. | Verify marker absence through logs, exports and restored state, grant scope and withdrawal. No account or subscription qualification. |
| D4 · Continuation | Qwen3 generated four native-session coding turns, with competing journals and **injected sibling reminders**. Separate real inference covered delegation and tracked edits. **Scripted provider:** native `/tree`, sibling selection, attachment retention and restore under a fresh ID. | Inspect lineage and tool receipts. No evidence of model interpretation of an attachment or model-authored sibling branches. |
| D5 · Host review | Paired moves, binary deletion, stale destination refusal, merge, scoped Apply, Absorb and Undo with independent indexes. [Same-kit cuts](#same-kit-supplement) include stale and interrupted Undo. | Independently inspect destinations, disabled exchange, protection and journal recovery. Replacement cuts do not cover every filesystem operation. |
| D6 · Decision | Three-sample cost comparison, detached idle soak, tool lifecycle and cold rollback. [Separate measurements](#same-kit-supplement) cover interactive response, allocation and two simultaneous Drafts with a nested worker. | Reconcile prior rows, headroom, trusted installation and rollback. No concurrent inference benchmark or automated adoption. |

**Reproduction boundary:** use the frozen `scripts/rust-workspaces.py`, `rust-storage.py`, `rust-recovery.py` (cold and `--reboot --active-writer`), `rust-rollback.py`, `rust-cost.py` and `rust-tool-cost.py` under their documented guards. For `rust-daily.py`, supply `--bay`, `--omp`, `--qwen3` in four separate guarded scopes: no scenario flag, `--continuation-only`, `--delegation-only`, `--tracked-edit-only`. The lab used `taskset -c 0,2,4,6`; do not relax admission to finish a run. Stop owned workloads and verify cleanup after failures. Keep old registries untouched and [recover into independent storage](reference/rust.md#rehearse-an-upgrade-and-rollback).

**Excluded:** `ae6182a3d` interactive inventory and `dd5555dbd` name suggestions postdate the kit. The `555f4467f` root-clone probe exercised the same host with a later runner; it is supplemental, not part of the frozen card. Earlier records below retain their own scope. The independent maintainer owns the next decision; the [operator boundary](operator-boundaries.md) remains in force.

#### Independent reproduction

**2026-12-21 · D0–D6 partial · evaluation only.** A separate review agent, not the implementing Worker or a human release maintainer, executed the nominated kit on the same Linux x86-64 host with fresh disposable data. The default local-model run **failed**. Do not combine three passing scenarios with an earlier success to claim a complete pass.

**Provenance.** The local Git tree `675edfbd2db80645f0dddd09e62680fe681bc136` matched the Source Network GitHub commit record. Neither commit nor package was signed. Compared the three pins above, then extracted `git archive 4ff72ba4a11c3cab8b298ff55bd4c7c38f29c585` into a new directory without build targets. With Rust 1.85.1, existing offline crate and Alpine inputs, two Cargo jobs, a fresh home and the frozen `sh scripts/rust-package.sh`, the entire tar matched the original byte for byte (`cmp` and SHA-256). This reproduces a build using shared dependencies, not independent toolchain trust. The packaging PTYs passed including cancellation, competing creation, rename, stale review, Git observations and repeated recovery. All further runs used the originally extracted host, **not** a rebuilt substitute.

**Protocol.** Use the card's four external fixture pins and the [supplement commands](#same-kit-supplement) with the review and exchange drivers at `aaa7879a0` for separate cut counts. All daily runners and storage tests came from the nomination. Use fresh private Herdr and registries, `taskset -c 0,2,4,6`, no personal configuration, 5 GiB, no swap, 512 tasks and four CPUs per lab scope. Storage used 2 GiB, 64 tasks, two CPUs and bounded tmpfs. Preflight deferred under pressure. Inference used separate serial scopes and the unchanged quiet-window guard. The checks below group observations by gate; they do not certify all checklist items.

| Gate | Independent observations |
|---|---|
| D0–D1 | Discovery created nothing; one competing creator won. Invalid lock, missing store, missing staged tool and denied user namespace refused. Scripted private daily run passed worker, detach, terminal loss, reattach, emergency cleanup and canary checks. |
| D2 | After supervisor loss, synchronized late edits and private note survived without a fabricated save or Original change. All four separately inventoried trees matched after extraction: protected Beginning, two manual saves and Stop. Cold source-free import matched both generations and rejected three invalid inputs. Backup, journal, lock and receipt exhaustion each recovered. Not a physical-device or unsynced-write guarantee. |
| D3 | Synthetic Git permissions and revoked routes passed. The local model route returned 502 when unavailable, 200 when authorized, then 403 without another upstream call. No personal subscriptions or production API keys tested. |
| D4 | Scripted attachment and branch recovery passed. Real Qwen3 continuation passed all four Herdr turns including newer decoys and source-free recovery. Tracked edit passed offline rebuild. Delegation first stopped at memory full PSI avg10 1.76%, zero scope OOM kills. A later isolated run verified one Bash and one write receipt, unchanged Original, revocation and 288 C assertions. Default Qwen3 failed as detailed below. |
| D5 | Apply and Absorb including merge, moves, binary deletion and Undo passed. Separate release-host interruption checks counted six forward, six Undo and four recovery cuts plus six stale Undo and four stale recovery refusals. These are nested assertions, not 26 independent runs. |
| D6 | Native/Draft cold first command 1.60/45.53 ms; median of three reattachments 1.83/2.39 ms. Two simultaneous Drafts wrote separately. Lab anonymous memory before, with allocation, with nested offline OMP and after Stop: 29,282,304 / 72,265,728 / 222,347,264 / 36,003,840 bytes. Sampled, not peaks. No readiness promotion. |

**Failed control and diagnosis.** The default `--qwen3` invocation returned `142` for `21 * 2` instead of exactly `42`. The runner correctly stopped before the nested arithmetic and automatic write checks. A separate diagnostic attempt stopped at full memory PSI avg10 1.45% before inference. In an isolated diagnostic run, a Python thread profile callback observed `HTTPResponse.read` return bytes in `LocalModel.native` during `shutil.copyfileobj`. For the no-tools arithmetic request, the joined SSE `delta.content` was already `142` on the llama-server side, matching OMP. No response rewriting or prompt change. SHA-256 of `json.dumps(messages, sort_keys=True).encode()` was `004a8780531bcd58b59997b416cde723b5c0c9778365993e040a75fae0608bcf`. This locates the wrong answer before forwarding; it does not explain why the earlier run differed. The diagnostic is not a replacement qualification run.

**Disposition.** All eight temporary daily roots were absent after teardown. Private receipt checksums verified; no project data published. Worker: compare effective context and model settings across runs, add an independent deterministic transport check, and retain the original answer and coding criteria. Reviewer: repeat the failed path and reconcile remaining card controls, including independent backup custody, before a human adoption decision. No Live, external subscription or new binary inherits these results.

#### Same-kit supplement

2026-12-21 · D2 **Partial** · supplemental drivers, same `4ff72ba4a` binary. Guarded [cold rollback](reference/rust.md#rehearse-an-upgrade-and-rollback) from host `8175813ad1da3c53017e8df530d3fce7cea0f985c7e467893c03d02836e126f6` passed after a pressure hold. Prior, candidate and rollback project/home inventories matched; later changes matched a separate inert recovery. Two ancestry points, pinned extraction, rejected stale approval after substitution of another valid archive, wrong pin, wrong key, replay and no inherited grants. Private receipt written after cleanup.

**An unsynced edit was lost.** On the same host and kit, run [persistent disk recovery](#reproduce-the-storage-and-recovery-checks) with `--reboot --active-writer --inflight`. The confined writer synced the project and home, including a one-byte file containing `A`. After both inventories were recorded, a FIFO released the writer to overwrite only that byte with `B` without syncing. The host observed a different full-tree digest, killed QEMU and booted again. The project matched the prior `A` inventory, not `B`. The home, original, Git index, history and three extractions matched, no Stop was fabricated, and the new process could read the synced files. Guest stopped, disposable volume removed. Either complete inventory is admissible; any other change fails. This is one guest-loss observation, not a filesystem or physical power-loss guarantee.

2026-12-19 · D0/D1/D2/D4/D5/D6 · operator evidence, **evaluation only**. Same host, extracted `4ff72ba4a` binary and fixture hashes above. Only the test drivers changed. Private receipts retain checksums, outcomes and measurements, not pane contents or project files. Independent review remains open.

- **D0/D1:** frozen daily runner, no Qwen flag. Missing registry stayed absent; missing storage refused; competing creation produced one winner. Invalid active lock, withheld staged tool and unavailable user namespace blocked execution. Dirty Git seed matched. Worker, MCP, private Herdr and emergency cleanup passed. D4 attachment evidence in this run was scripted.
- **D2:** before each save, independently hash a sorted inventory of relative paths, modes, file digests and link targets. Kill the disposable supervisor after syncing late staged, unstaged, ignored, moved, deleted, untracked and private-home changes. Latest tree and private note survived; no fabricated save. Reopen and Stop, verify and extract protected Beginning, two same-label manual points and Stop. All four matched their separate inventories; Original unchanged. Not an independent human witness, unsynced-write test or full home restore.
- **D5:** release host under GDB, `renameat2(RENAME_EXCHANGE)` entry before write one and return after one or two replacements. The original `cuts.txt` has **12 lines**: six forward and six Undo cases across Apply and Absorb. Four of those cases also interrupted recovery. The six Undo cases tested stale confirmation after a destination edit; the four interrupted recoveries tested stale recovery approval. These are assertions inside the passing cases, **not separately recorded results**. Fresh review recovered exact contents and unchanged checkpoint list. Debug-symbol mode passed separately, excluded from kit evidence. Future runs with the updated driver require a final `Verified totals:` line separating forward cuts, Undo cuts, recovery cuts and the two refusal counts. Do not retrofit that line to historical receipts.
- **D6:** first executed command in ms (native / Draft): cold 1.74 / 58.87; reattach 1.69 / 2.79, 2.09 / 2.29, 1.71 / 2.59. Lab anonymous bytes: 32,055,296 before, 75,001,856 with both shells and a 32 MiB allocation, 227,794,944 while the other shell ran OMP → offline OMP blocked on a FIFO, 36,065,280 after release, recovery and Stop. Separate same-name writes verified. Samples, not peaks or model latency. Allocated bytes (`st_blocks × 512`): Original 69,632; changed Draft project 81,920, private home 171,347,968, history 151,552; registry tool store 332,595,200 separately. Not exclusive physical usage or a per-project forecast.

Reproduce from the repository root with an independently verified absolute `KIT` directory, `OMP` executable and `BAY_E2E_FIXTURES` directory. Use supplement drivers at `6b9f4228b`, not a rebuilt host. Run sequentially on an admitted quiet host. One development attempt stopped at full pressure 1.08; incomplete worker-startup trials and pressure stops do not count. The final guarded run completed cleanup. Reject partial receipts or a missing final success record.

```sh
set -eu
umask 077
proof=$(mktemp -d "$PWD/.build/review.XXXXXXXX")
mkdir "$proof/card"
git archive 4ff72ba4a11c3cab8b298ff55bd4c7c38f29c585 scripts tests/e2e > "$proof/card.tar"
tar -xf "$proof/card.tar" -C "$proof/card"
export BAY_E2E_FIXTURES
guarded() {
  systemd-run --user --quiet --scope -p MemoryMax=5G -p MemorySwapMax=0 \
    -p TasksMax=512 -p CPUQuota=400% python3 -IB "$@"
}
host=6d12735132a680ccbb19f1caccb2803e674d0b2c81adc04414b7bada1f9331be
test "$(sha256sum "$KIT/bay" | cut -d' ' -f1)" = "$host"
guarded "$proof/card/scripts/rust-daily.py" --bay "$KIT/bay" --omp "$OMP"
guarded scripts/rust-review.py --card "$proof/card" --bay "$KIT/bay" \
  --sha256 "$host" --omp "$OMP" --out "$proof/summary.jsonl"
guarded scripts/rust-exchange-crash.py --bay "$KIT/bay" --syscall > "$proof/cuts.txt"
```

**Maintainer rule:** update this table and the next task when evidence changes. Add a dated, sanitized record with ID, source revision and candidate digest, platform and tools, command or linked protocol, observations and failure controls, recovery and cleanup, remaining exclusions and next owner. Link it from the corresponding row. A test file link is a starting point, not a run result. Reopen affected rows on regression or changed assumptions. [Status and continuation rules](planning/README.md#how-to-continue-without-losing-work).

#### Storage and settings candidate

**2026-12-19 · D0–D5/W1 · Partial · Linux x86-64 · `4ff72ba4a`.** Unsigned `make rust-package` archive SHA-256 `09a767965c6131694e7f2d9a5c70a89fc2e047ef0460629463409b386e5c022d`; extracted `bay` SHA-256 `6d12735132a680ccbb19f1caccb2803e674d0b2c81adc04414b7bada1f9331be`. Private [daily protocol](planning/daily-agent.md#qualification-boundary), Qwen3-1.7B Q8_0 `061b54daade076b5d3362dac252678d17da8c68f07560be70818cace6590cb1a`, same OMP as [reviewed enrollment](#reviewed-enrollment-and-paired-moves). One invocation per scope; 5 GiB, no swap, 512 tasks and four CPUs for the combined agent lab, not per Bay.

- [Workspace PTYs](../scripts/rust-workspaces.py), including repeated recovery below, and [cold rollback](../scripts/rust-rollback.py) passed. [Storage drill](../scripts/rust-storage.py) rejected a changed warning and insufficient reserve without publishing. Backup, journal, lock and receipt exhaustion recovered. [Guest recovery](../scripts/rust-recovery.py) passed both cold import and `--reboot --active-writer` with three retained trees after abrupt QEMU loss. Not physical device loss.
- [Daily](../scripts/rust-daily.py) with `--bay`, `--omp` and `--qwen3` passed scripted branch and attachment recovery, pinned enrollment, paired moves, an independently generated nested response and a real scoped write with three held-out inputs. Separate `--tracked-edit-only` passed offline source-free rebuild; `--delegation-only` passed model-invoked OMP writing and 288 C assertions after revocation.
- **Continuation passed after host recovery.** Earlier `--continuation-only` runs stopped under full memory pressure (10-second averages 1.06%, 1.24%, 1.68%; no scope OOM kills). A separate admission refusal at 1.20% launched no model. The unchanged guard admitted an isolated run at 0.00% over ten seconds and 0.02% over a minute. [All four Herdr turns](../scripts/rust_continuation.py) passed on the same package: `triple`, `scale`, `convert`, `multiply`. The native conversation survived the newer decoys and the source-free restore. Each scoped change was tested after revoking model access. This is still not independent release review.
- **D6 · three samples, not a performance guarantee.** [Cost runner](../scripts/rust-cost.py) with `--samples 3` and Rust 1.85.1 measured native → Draft medians in ms: Git 8.980 → 9.071, incremental compile 19.156 → 18.501, watched replacement 0.053 → 0.064. A fresh batch **including Stop** was 0.511 → 58.193; this is not terminal reattachment. [Tool lifecycle](../scripts/rust-tool-cost.py) passed upgrade, rollback, Trial pin, prune and independent reinstall.
- Use the `4ff72ba4a` workspace script with `--soak --pi PATH --runsc PATH` for this kit. A newer script failed at its newly introduced name suggestion assertion, before idle testing. Matching revisions passed gVisor, offline Pi recovery, timer contention and detached resume. Measured idle expiry 60.06 seconds; controller 0.00203% and workload 0% of one core. No Pi subscription test.
- **D3/W1 · same host, separate scripted daily run:** [root clone drill](../scripts/rust_git_probe.py) exercised a [folderless project](reference/rust.md#clone-without-a-host-checkout) against a disposable loopback Git smart-HTTP service. Status reported clean, staged deletion and one commit ahead without contacting the service. Fetch could not push. A separate push published the private commit to a test branch. After revoking both routes, restoring the pinned clone restored the original HEAD and file, neither reconnected nor changed either upstream branch. No external account, LFS, submodule or public GitHub claim.

**Separate debug coverage · `ae6182a3d`** host `12cd769891722447a69c62ca7fd8edb9c714f761f42fd6dc61e7b4d183a18340`. Guided `files` listed ignored names without contents, cancelled without creating, refused a changed tree and accepted a fresh review in the workspace PTYs. [Draft tests](../crates/bay-cli/tests/draft.rs) checked candidate origins across defaults, profile and workspace, explicit false, entry replacement and invalid preferences without changing the lock. This does not extend packaged model evidence to that later build.

#### Repeated Draft recovery

**2026-12-19 · D2 · Partial · Linux x86-64 · `ba90be0c7`** release host SHA-256 `3c9c36e400dad7720944b48e20ee5fc3ea24fc36331c376d1e22603df9da053b`. Run `python3 -IB scripts/rust-workspaces.py --bay "$binary"` in a delegated test scope. [PTY drill](../scripts/rust-workspaces.py): non-Git bound Draft and folderless private Git repository initialized offline. Each had a setup Stop, two same-label saves of identical content, then four edit/Stop cycles. Killed the verified disposable supervisor after flushed writes in cycles one and four. The history did not advance on loss; private notes and newer edits survived reopening by UUID. Sequence, parent, manifests and independent extracted trees matched after recovery and each Stop. Default retained Beginning plus three; `retain="all"` kept all eight. The independent original edit stayed untouched.

The initial debug run timed out at registry initialization during host I/O pressure. The release run passed after pressure subsided. No remote clone, unflushed-write, agent session or machine-loss claim. Runtime owners must repeat per provider.

#### Reviewed enrollment and paired moves

**2026-12-19 · D0/D4/D5 · Partial · Linux x86-64 · `ed40616c0`** with [daily drill](../scripts/rust-daily.py) `90cd8790d`. Unsigned archive SHA-256 `209319c44d1547dc7e175916b846a257ba24cba48185922610d81ea95040cd14`, extracted host `ad0c4714f1d12ac21c35f7fc58fb34f660917df1205a209b89f77b6802a1bfda`, OMP `1089af270361ddbd299e1a0720dc5c428cf237529cc991af968eb3c83f930f1d`. Workspace PTYs and rollback passed. Run `python3 -IB scripts/rust-daily.py --bay "$kit/bay" --omp "$(command -v omp)"` in the guarded private lab. Real OMP and Herdr with scripted model responses passed, including:

- Review Git metadata, ignored files and startup inputs. Change one ignored byte without changing length. Refuse the stale approval, then create exactly the freshly reviewed UUID.
- Apply and Absorb three selected paths each: remove the old name, add an executable at its new name and remove a binary file. A late collision refused the whole operation. Undo restored the destination inventory, left the source intact and preserved independent indexes and the matched protected point.
- Cold import of both generations without sources; three invalid imports rejected.

Separate Qwen3 runs stopped under host pressure, first during route testing and later during nested OMP (memory full PSI avg10 1.16 and 1.04 respectively). No complete real-model result for this package. The guard stayed enabled.

#### Interrupted exchange and reversal

**2026-12-19 · D0–D5/W4/W6 · Partial · Linux x86-64 · `a381c5690`.** Unsigned preview archive SHA-256 `77079ad0479002ce192b80e86045d8cd06ee91dccb5b116850e020f7c68806be`, extracted host `35943c3c45a2747051299c975a7f0230d44e422a4d9ebb1dcb98a3fa1b3d60ca`. [Rollback](../scripts/rust-rollback.py), [workspace PTYs](../scripts/rust-workspaces.py) and [private Herdr](../scripts/rust-daily.py) with local Qwen3 (ordinary run and `--continuation-only`, same guard and pins as [console creation](#console-creation-review-and-entry-outcomes)) passed. This includes reviewed Undo, a real scoped model write with three held-out inputs, nested worker confinement, native branch switching, supervisor loss, cold resume and four continuation turns. Separate debug rerun of the matrix below also refused reversing a completed recovery and resolved the original interrupted ID to the recovery receipt. No GDB cuts on the packaged host. This does not transfer the earlier delegation, tracked-edit, performance or machine-loss evidence to this build.

**2026-12-19 · D5/W4/W6 · Partial · Linux x86-64 · `3dda01045`.** Debug host SHA-256 `422541001ed80a25c46d05cf8703511647e0cbd79fd52439dffe5597bcd33035`. Run `cargo build --locked -p bay-cli` then `python3 -IB scripts/rust-exchange-crash.py` with GDB (tested with 18.1). The [drill](../scripts/rust-exchange-crash.py) launches its own debug children under isolated temporary homes. It requires local debugging of child processes, not attachment to a running workspace. Do not weaken machine policy to run it.

- Apply, Absorb and Undo of each: interrupted before replacement, between two replacements and after both before verification. All 12 combinations exposed the original pending ID through status, plan and console, refused ordinary save and stale approval, cancelled the console review without writing, and preserved prior checkpoint history after recovery. Each two-write case also interrupted recovery itself halfway and retried only the outstanding file. A third version blocked rollback without overwrite.
- [Workspace PTYs](../scripts/rust-workspaces.py) confirmed both Undo destinations, Keep both, later-edit refusal, pagination, focus and paste cancellation. [Draft tests](../crates/bay-cli/tests/draft.rs) used a failed receipt output after commit, then checked lookup without repeating the write. Temporary directories removed on exit. These are process interruptions, not whole-machine power loss. Unverified staging directories may contain displaced files; never assume they can be discarded. Independent pilot review remains separate.

#### Console creation, review and entry outcomes

**2026-12-19 · D0/D2/D4/W4 · Partial · Linux x86-64 · `f68dacdb5`.** Unsigned preview archive SHA-256 `4cae5ef171cab0892576608a2c57387135a0f8ecef7657192f689059585d1af3`, extracted host `b08a3b070797bfe60cd74874fbe4681e8189c2e945e2f602164d4ce46961e5f8`. Verified both archive members. Not the selected-entry candidate or human signoff.

- [Workspace PTYs](../scripts/rust-workspaces.py) on the extracted host: cancelled before and after copy review; `n` left the new Draft stopped, bare first use opened it, a competing binding blocked publication. One-shot exit 23 remained visible after manual shell use. Explicit reset permitted a second invocation; interrupted supervisor recovery retained the claim without inventing an exit. Explicit Stop used `on_empty = "keep"` to avoid racing normal empty shutdown.
- [Rollback](../scripts/rust-rollback.py) recovered both independent archives. [Private Herdr continuation](../scripts/rust_continuation.py) under the same limits and `--continuation-only` protocol as [console recovery](#console-recovery-after-source-loss) passed triple, scale, convert and multiply with native OMP `1089af270361ddbd299e1a0720dc5c428cf237529cc991af968eb3c83f930f1d` and local Qwen3. This run did not repeat the other model scenarios.
- Separate debug [console drill](../scripts/rust-console.py) exercised a long checkpoint label at 80×12, refused early approval and preserved the selected UUID during paging. [Storage drill](../scripts/rust-storage.py) at `dd01fbc3f` exercised pressure and interrupted saves. Neither establishes package-wide release clearance.

#### Conversation preview and cold recovery

**2026-12-18 · D0–D6 · Partial · Linux x86-64 · source and runners `08fe0311e`.** Unsigned archive SHA-256 `5cecd94ad9550473454dbb500d1fdf174b3b5dd1faf82b985ce3160f7b2460a1`, extracted host `4578790748e4e1119cad33b8c18a0f472723ecd11c630f23dd9b9cd1b6e50394`. Historical evidence only; see the [current review card](#ordered-proof-card).

- Ran the four [private Herdr paths](../scripts/rust-daily.py) separately under the same cap and affinity as [console recovery](#console-recovery-after-source-loss). Native OMP preview identified the correct journal after source loss; cancellation, four real coding turns, competing histories, separate scripted attachment recovery, model-initiated delegation, tracked edit and offline rebuild passed. Same two coding fixture hashes. [Pi PTYs](../scripts/rust-workspaces.py) reported missing history rather than a competing ID, then previewed the restored choice. No model account.
- The same host passed the workspace drill with `--pi`, `--runsc` and `--soak`, [tool lifecycle](../scripts/rust-tool-cost.py), [storage pressure](../scripts/rust-storage.py), [cold rollback](../scripts/rust-rollback.py) and both [offline and active-writer reboot](../scripts/rust-recovery.py) cases. Synced writes only for abrupt QEMU loss. Disposable registries and guests. Registry, confinement, broker, Draft, capture, lifecycle, exchange and transfer source tests passed separately.
- Cold command native/Draft 1.85/41.93 ms; Draft reattachments 1.70–2.06 ms. Two Drafts: lab anonymous memory 52,412 → 88,232 → 52,436 KiB. Idle expiry 60.06 s. [Three paired samples](../scripts/rust-cost.py), median native/Draft milliseconds: Git 8.32/9.32, incremental Rust 17.19/17.36, watcher replacement 0.059/0.068, fresh batch including Stop 0.46/59.00. Repeated cold jobs still pay launch and shutdown costs. These are small synthetic workloads, not a general performance guarantee.

#### Console recovery after source loss

**2026-12-18 · D2–D4 / R1 / R3 · Partial · Linux x86-64 KVM · host `1085f8b10`.** Unsigned preview archive SHA-256 `d9bc3ad0c78ad239a12a2e857b09b8ed02d8cb248a6f72735a85de12e5637cea`, extracted host `10a7f98cfe9e26acf9a03988f9dbf243912fd3057cddbdf443ca587355f80ab8`. Not a replacement for the independent maintainer review above.

- [Real continuation](../scripts/rust_continuation.py) `cccb168e1`: same local OMP and Qwen3 pins and guarded command as [selected entry](#selected-entry-candidate), with `--continuation-only`. The first run crossed the 900 MiB scope reserve during turn three. Retained the 5 GiB cap, reserve and context window; used 128-token prefill batches and removed the disposable executable staging copy after installation. All four coding turns passed: manual shell, nested binding, explicit UUID after source removal and SHA-pinned fork, then `bay -i`. Escape left both journals and stopped state intact. Confirm resumed the selected branch, not the newer journal. Branch reminders were synthetic; the model received the active reminder but not its sibling.
- Separate [broad daily drill](../scripts/rust-daily.py) without `--continuation-only`: missing selection refused without creating a replacement, scripted attachment recovery, real nested generation, route revocation, stale Apply and Undo passed. [Storage](../scripts/rust-storage.py), [cold rollback](../scripts/rust-rollback.py) and [recovery](../scripts/rust-recovery.py) passed, including `--reboot --active-writer` with abrupt QEMU loss **after sync**. Not proof of unsynced write durability.
- Separate [delegation and tracked edit](../scripts/rust_delegation.py) runs on this same extracted host matched the earlier fixture hashes. The parent called Bash once, the child wrote the C implementation, and the revoked-route rebuild passed 288 assertions. The tracked edit left the host untouched and rebuilt offline after source-free recovery. All four model paths passed separately; this does not include later console changes.
- [VM group](../scripts/rust-vm.py) `240b4e34b`, `--case group`: each recovered microVM and full VM refused a missing image, then failed its on-open checkpoint after provisioning with a 1 MiB budget and 1.5 MiB of pending random data. No fallback, custody marker or rotated history. Removing the budget let both open twice, with the same pending digest and exactly two open checkpoints. Disposable registries and guests; no live credentials, hardware-loss claim or custody transfer.

#### Private-kernel group recovery

**2026-12-18 · R1/R3 · Partial · Linux x86-64 KVM · `b02771dbf`, [VM drill](../scripts/rust-vm.py) `249beddfd` `--case group`.** Debug host SHA-256 `df8ee0fad9a949a1d823a0262741da8df45fcc231ed59e0c45a9e12171a5c86f`. A first run stopped at the memory-pressure guard and cleaned up. Under the unchanged guard after a quiet baseline, a microVM and QEMU Draft recovered into a fresh registry. Without images, both refused execution without adding open checkpoints or leaving disk custody. With exact images installed, each read the original project and private note, wrote independently, stopped, reopened and verified the new write. Two successful cold opens produced two open checkpoints. Original markers and stopped state remained intact. Disposable homes removed. Nineteen focused tests, Clippy and code shape passed. No shared volume, exclusive move or physical second machine involved.

#### Mixed-barrier group recovery

**2026-12-18 · R1 · Partial · Linux x86-64 · `fb17f45d6`, [workspace lab](../scripts/rust-workspaces.py) `d959d03c2`.** Debug host SHA-256 `60c680f03aea81c7ed256c7ad097560d63e45c3ce5f06d3ae3aa4e40efebbdea`. Under a delegated 5 GiB scope run `--group-recovery --runsc "$BAY_RUNSC"`. After removing the source registry from its path, default fork refused missing images. Deferred recovery preserved Process, container and gVisor pins; neither image-backed project executed a fallback command. Reinstalling the exact OCI image enabled all three and a selected container fork to read their distinct files. Disposable registries removed. Focused tests (87), Clippy and code shape passed. This drill does not exercise private disks.

#### Pinned transfer cancellation

**2026-12-18 · R1 · Partial · Linux x86-64 · `6d59a1e86`.** Debug host SHA-256 `528ec351345c992dddda1ab82436b385146b212bd8efe5a5bae947df28d96704`. In a disposable registry, export 1,500,000 random project bytes, hash the archive independently, [transfer](reference/rust.md#recover-without-handing-over-permissions) with `--sha256`, `--begin` and `--bytes-per-second 1024`. After the resume ID appeared on stderr, concurrent Cancel refused. SIGKILL of the copying CLI left `paused`. Cancel and repeated Begin returned `cancelled`, without publication. A new copy completed. Removing the source archive and setting aside the registry still allowed pinned import with exact project bytes. The temporary lab was discarded. Fifteen transfer tests and two adapter tests passed, including a reconstructed interruption between cancellation and reclamation; Clippy and code shape passed. Same-host test, not a move or a power-loss claim.

#### Whole-group offline fork

**2026-12-18 · R1 · Partial · Linux x86-64 · `cc43da7bf`, [storage drill](../scripts/rust-storage.py) `533e8e824`.** Debug host SHA-256 `89e31a28bf917598d87b63610d79125b9987f1de4a55d7f923bb12b17bd13928`. After removing the disposable registry, a pinned group fork refused publication when the destination reached the 256 MiB recovery reserve. No registry or temporary entries remained. Releasing the allocation and retrying the same approval recovered both projects, homes and ancestral histories with matching modes and bytes. Both new Beginnings verified. The stored mapping matched stdout. Focused CLI, Draft, group and recovery tests (87), Clippy and code-shape checks passed. Covers private Process Drafts, not cross-machine writer fencing or power loss during publication.

#### Group backup under disk pressure

**2026-12-18 · R1 · Partial · Linux x86-64 · `cf2feacfb`, [storage drill](../scripts/rust-storage.py) `5e7feb3a9`.** Debug host SHA-256 `d61573b58e00e61b94a2ca0cba4d4e035a222c05c84b90949045e8c1628ca8fd`. With 18 free pages on a dedicated tmpfs, a two-member backup failed with ENOSPC. No partial output remained; both source inventories matched. After freeing space the reviewed retry produced a matching ciphertext digest. Removing the disposable registry and importing by digest recovered both projects, homes and histories without recreating the registry. Eleven group and fourteen transfer recovery tests, Clippy and code-shape checks passed. This is inert recovery, not ownership transfer.

#### Retired conversation across all barriers

**2026-12-18 · R3/W5 · Partial · Linux x86-64 · `b96a890f2`, [route runner](../scripts/rust_routes.py) `d23d59a6b`.** Unsigned kit SHA-256 `4e41c57449084e0924cf012b164ce11c3282509901195caff82e95ab09f75c5d`, extracted host `db08b2adf103b41536000bd375f076c6fab9f337d904d8c1d8b02cebc549c49c`. `scripts/rust-vm.py --case routes` pinned an encrypted synthetic Pi checkpoint, cleared selection, removed the source journal and changed entry to shell before the first transition. All 20 directed migrations and five reopens preserved the pin and passed verification. Back on Process, explicit `--adapter pi --cwd project:/` recovered the original random message with a fresh ID, shell still selected. This tests cold data continuity, not Pi execution inside each guest. A malformed JSONL fixture was rejected before the corrected run.

CLI and Draft tests (61), Clippy and code-shape checks passed. A separate debug Herdr run missed the 10-second manual shell readiness deadline; cause not established. The extracted optimized host passed the unchanged OMP and Pi drills, cold rollback and both reset-generation imports. This does not replace daily candidate review.

#### Receipt-bound five-provider recovery

**2026-12-18 · R1/R3 · Partial · Linux x86-64 · `e4085fe07`, runner `f62f17958`.** Unsigned preview archive `dbd131e327303d5a718cab66e6df6c15b81b8bff269864dbe09de94de805e6b5`, extracted host `4d88f98a7f5c73133b4c7d3c959af4bdee93951110bf43439c06167b35fdb4bd` (SHA-256). Cold rollback passed. The guarded [routes case](../scripts/rust-vm.py) completed all 20 directed barrier changes and five same-provider reopens on this machine. For each change the [runner](../scripts/rust_routes.py) compared the receipt to the preview plus an independent archive digest, imported with `--sha256`, checked private files and history, and replayed four publication boundaries. [Same-provider replacement and reversal](../scripts/rust-rebuild.py) passed for Process recipes and Container and gVisor images. Reopening a VM is not an image rebuild. These are local, stopped transitions with reconstructed interruption states, not physical power loss or a two-device writer transfer.

**Separate debug build `2d7952b4c`.** `bay migrate receipts` retrieved committed receipts after the original backup and key were removed. The [workspace drill](../scripts/rust-workspaces.py) compared CLI details to actual Process → Container → gVisor → Process receipts. CLI binary and Draft tests (61), Clippy and code-shape checks passed. Receipt discovery does not authenticate a backup or establish its availability.

#### Rollback archive identity and reset pressure

**2026-12-18 · R3/W5 · Partial · Linux x86-64 · `e57be9815`, debug host `b8925bd21209cb30301d308897fc2e35021012e1a16d115bcc902232cd74aa6e`.** [Transfer](../crates/bay-transfer/tests/recovery.rs), Draft and CLI binary tests passed (72), including another valid archive for the same UUID, hard links, truncation, disappearance, and Draft → Live → Draft receipt hashes. Clippy and code-shape checks passed. The [workspace PTY drill](../scripts/rust-workspaces.py) independently hashed each rollback archive and compared the durable and returned receipts on Process → Container → Process. This is not a five-provider qualification.

[Storage drill `827884640`](../scripts/rust-storage.py) passed on this debug host and the extracted `c4b9049a6` host below. With a dedicated 8 MiB tmpfs, leave zero through three pages above the reserve during a paired encrypted reset. All four attempts refused, reconciled to the exact original inventory and retained the prior encrypted save. After freeing space the reviewed retry created one protected pair and recovered a separate conversation without changing selection. This used a synthetic Pi journal, not a running harness.

#### Protected reset with a selected conversation

**2026-12-18 · W5/D2 · Partial · Linux x86-64 · Rust `c4b9049a6`, drills `5ef1e49c0`.** Unsigned preview archive SHA-256 `e6a5d8fd4fba278b82181e7e8a00fa89efad50bc5525b34cefab7f7c51e136a0`, extracted host `507b9157037462acf4cc5a35961c7bb9e983261e16b98c42687530a6112c5145`. Distinct from the daily candidate below.

- [History](../crates/bay-history/tests/session.rs) and [publication cuts](../crates/bay-history/src/publication.rs): mixed legacy and separate object addresses, expiry, identical project bytes unable to replace missing ciphertext, and process death at staging, rename and publication. Recovery yielded either the prior history or one protected paired Beginning with its encrypted component. History and CLI Draft/binary tests: 91 passed; Clippy and code-shape checks passed.
- [Pi PTYs](../scripts/rust-workspaces.py) with `--pi`: selected an imported conversation, reset, recovered `origin` under another fresh ID and opened it in Pi. [Private Herdr](../scripts/rust-daily.py) with `--omp` and the lab endpoint: recovered OMP attachments and branch after paired reset, unchanged original and Draft, no automatic selection. After removing the source and registry, both independent encrypted exports matched their respective inventories. A wrong key, corruption and truncation were refused.
- [Storage](../scripts/rust-storage.py) and [rollback](../scripts/rust-rollback.py) also passed on this kit, including four disk-exhaustion cases. These were separate drills, not disk exhaustion during an encrypted reset. No personal settings, human sign-off or permission to downgrade a registry in place. See [reset instructions](reference/rust.md#encrypted-conversation-checkpoints).

#### Maintainer checklist · 758f2d205 only

**Historical reference only.** The [ordered proof card](#ordered-proof-card) supersedes this nomination. The earlier source tests (7 registry, 8 confinement, 12 broker and 9 exchange) and rollback reference `8175813ad1da3c53017e8df530d3fce7cea0f985c7e467893c03d02836e126f6` belong only to this earlier record. They do not qualify the nominated host.

#### Selected entry candidate

**2026-12-18 · D0–D6 · Partial · `758f2d205`, runner `9f12f0cfa` · Linux x86-64 `7.3.8-1-cachyos`.** Unsigned `make rust-package` archive `309bfcfdf29cfb0fe4d7d511186df87fc422edc1dd08be48f9fef0a36de7285a`, extracted host `9fd1b9b969cf158a3b3f199764a58cdb55a144b03bd8aa579a82a13d90f41657`. Same OMP and local weights as [coding continuation](#coding-continuation). Use its guarded command with `taskset -c 0,2,4,6` before `python3` on this host, once with `--continuation-only` and separately without. Earlier attempts hit the memory pressure gate; both modes passed separately with those four CPUs. No guard changes or general hardware recommendation.

- **Configured entry.** In [private Herdr](../scripts/rust_continuation.py), the initial manual shell ran OMP and its extension-started arithmetic child as below. We explicitly selected that journal once. Before each cold open the lab added two synthetic sibling reminders under the exact last assistant, each with a different random multiplier, then created a newer competing OMP conversation. From the bound folder, bare `bay` resumed the selected ID. After removing the source and registry, the independent fork started offline; the operator protocol installed the tool, approved a minimal OMP preset and Balanced route, selected the ID again and used `bay open UUID`. Neither follow-up supplied a native resume flag or repeated the multiplier. No automatic fork trust.
- **Result.** The [local bridge](../scripts/rust-daily.py) observed the chosen reminder and not its sibling in requests for each follow-up. New replies descended from the exact marker and preceding assistant. Prior journal rows and the newer decoy stayed intact. Only `triple.py`, `scale.py` and `convert.py` changed on their respective turns. Each passed three independent inputs in confinement after model revocation. The child solved arithmetic, not code. The broader run separately passed controller loss, Git and model denials, scripted native branch and attachment recovery, fresh encrypted conversation import, stale Apply, Undo, separate genuine inference and source-free import with three negative controls.
- **Durability.** [Storage](../scripts/rust-storage.py) refused stale low-space approval, preserved rolling history at reserve and recovered after backup, journal, lock and receipt exhaustion. [Offline recovery](../scripts/rust-recovery.py) verified the preimage, Beginning, divergent pair, independent host tree and retained private state without exchange authority. `--reboot --active-writer` passed orderly shutdown and abrupt QEMU loss **after sync**, not unsynced loss or a physical power cut. Guests stopped. [Workspace PTYs](../scripts/rust-workspaces.py) passed offline Live, frozen supervisor loss, lost Stop reply, timers and Pi encrypted recovery. [Tools](../scripts/rust-tool-cost.py) passed upgrade, rollback, Trial pin, prune and independent reinstall. [Cold rollback](../scripts/rust-rollback.py) covered the common format only.
- **Cost.** Native/Draft first command 1.80/46.96 ms; Draft reattachments 1.98–2.26 ms. Two Drafts: lab anonymous memory 52,132 → 88,008 → 51,064 KiB. Idle expiry 60.059 seconds. [Three paired samples](../scripts/rust-cost.py), median native/Draft ms: Git 9.34/8.39, incremental Rust build 18.25/18.67, hash 4.61/4.38. These small samples do not establish a speed advantage.

**Historical scope:** synthetic settings, explicit tool restrictions and local inference only. This build is no longer nominated for independent review.

#### Tracked source recovery

**2026-12-18 · D2–D4 · Partial · [selected-entry host](#selected-entry-candidate), runner `d93cf62ea`.** Same [input pins](#model-invoked-coding-child), except static tracked fixture and prompts SHA-256 `540f5ea29372431944e94d66a6a6a1cc4aba744b69d285e358525525884a0d54`. Use `--tracked-edit-only` instead of `--continuation-only`. The [tracked case](../scripts/rust_delegation.py) used an existing broken C file, `0644` sources under `0755` subdirectories, staged and unstaged changes to a separate file, ignored binary content and a synthetic published editor/agent profile. The profile API rejected the synthetic provider file without echoing its value. This assertion also ran on the new delegation pass.

A general prompt produced an incorrect edit and failed the byte comparison. With an explicit line number and replacement, the real model issued one Bash edit through bare Bay in private Herdr. Only the expected line changed; file mode, other project content and the original were unchanged. `make check` went from failing to passing 288 checks after revocation. After a manual checkpoint and encrypted export, the fixture removed the source project and registry. A fresh offline fork matched the project, index, modes, Vim file, native sessions and historical manifests/objects by inventory, and independently rebuilt and passed the same tests without reactivating OMP. The separate delegation and selected-lineage drills also passed with this runner. This verifies a directed fix, not independent bug diagnosis. Human profile and release review remain open.

#### Model-invoked coding child

**2026-12-18 · D1/D3/D4 · Partial · [same packaged Process Draft host](#selected-entry-candidate), runner `bc3256458`.** Use the guarded command below with `--delegation-only` instead of `--continuation-only` and the same CPU affinity as the selected entry test. The [delegation drill](../scripts/rust_delegation.py) uses a smaller prefill microbatch (128), the same 8,192-token window and default safety gates. Allow a quiet minute first. No private account, agent registry, host checkout or personal profile.

1. Create a disposable Git project containing a C header, failing fallback, Makefile and tests. Publish synthetic Vim settings, OMP defaults and two prompts via `profile diff-file` and exact scope approval. Compare each private seed with its reviewed text. The provider slot is separate: profile publication rejected the API-key field, including the dummy value. Never publish login data.
2. Confirm `make check` compiles and fails its assertion. Grant only the local model route. Open bare Bay in private Herdr. The parent was told the delegation command and chose the actual Bash tool call. One successful receipt ran `sh delegate.sh`. The script checked outside denials and launched another OMP with its own ID and `write` only. No startup extension or scripted model response. Both agents shared the same barrier, not separate Trials.
3. One successful child write created `src/clamp.c`. The parent remained selected. Both native transcripts, tool receipts and local generation log matched. Compare the output with the child call and verify everything else, including Git state and original host tree, is unchanged. Stop and revoke the grant before a separate confined `make check`. The rebuild passed **288 cases**, including equal bounds, negative values and integer extremes.

Earlier attempts timed out, made multiple calls or stopped on host pressure. The passing run created a new implementation, not an edit to an existing file. One write was observed, not required: the runner checks every tool result and permits repeated successful writes only to the same target. The canary ran in the delegation script before it launched the child, not through the child’s write tool. This is requested delegation, not autonomous decomposition or proof of a specific harness task API. The synthetic profile is not approval of a personal one. Keep the [independent recovery inputs](reference/rust.md#what-to-keep-for-an-independent-omp-recovery) separately.

<details>
<summary>Reproduction pins (SHA-256)</summary>

Compare before use. These identify the observed executable files and static fixture, not a signature or a fully pinned host distribution. The runner revision fixes the script templates; temporary paths, IDs and ports are fresh each run.

```text
9b6386f4ee4981c806f1523bee00956a34e6d04d2349b752d49f9e3e03ee9887  fixture and prompts
9fd1b9b969cf158a3b3f199764a58cdb55a144b03bd8aa579a82a13d90f41657  bay
1089af270361ddbd299e1a0720dc5c428cf237529cc991af968eb3c83f930f1d  omp
14d9e8bc8b4a9e0118d77c32266f76d461f09b40342eb23752960bd89f59929d  herdr
b2a258d5aa30eb78174382fce65f3b7eb7248b3f5e5a68458a96b948818978e8  llama-server
061b54daade076b5d3362dac252678d17da8c68f07560be70818cace6590cb1a  Qwen3-1.7B-Q8_0.gguf
50881f5e214fbcc3a96f869efb1bf8a2626c88d058a5a968a34d68f9f4608b20  cc
6f36064c643168dbe57adddebc60c63702f7b5cdf23739705d23c87fe5e8dce3  make
3fb0340259cfa27b52d785f79e698314e0981d66046b8dd7c4b4a0da2379bde6  git
a7adb079800910ff28fc05c7e1dd2441ff87fb09b369dbb7e82bcededdab079b  bwrap
11a51287d0930b391d86f710f948ae42897db00aeb844df166dcb494cf9bd398  python3
8b295dd95baa7ea00cb69f93badc00ff50d73d16932fdf47089618ee597355d7  sh
```

</details>

#### Coding continuation

**2026-12-18 · D1–D4/W5 · Partial · Rust `95762e32a`, runner `4f55c337e` · Linux x86-64 `7.3.8-1-cachyos`.** Unsigned `make rust-package` archive `aca985390235cce0cda0095b341d8d8aa03195f1a5f5b585849f342d73f0c438`, extracted host `6be56d9044b21332b549a7323b34692fccb1b37b5195c7279d9db3cd84f951d0`. OMP `1089af270361ddbd299e1a0720dc5c428cf237529cc991af968eb3c83f930f1d`. Only disposable registries, isolated Herdr and synthetic settings. Separate guarded runs on one host, not a single uninterrupted pass or a second device.

**Reproduce.** Use the [private lab](../tests/e2e/lab.py) prerequisites and pinned Qwen3-1.7B Q8_0. From this checkout set `host`, `omp` and `gguf` to the absolute paths of the verified executable, standalone harness and local weights. Run one case at a time on a quiet host. Omit `--continuation-only` for the broader [daily drill](../scripts/rust-daily.py). Never bypass an admission refusal.

```sh
systemd-run --user --scope -p MemoryMax=5G -p MemorySwapMax=0 -p TasksMax=512 -p CPUQuota=400% \
  python3 -IB scripts/rust-daily.py --bay "$host" --omp "$omp" --qwen3 "$gguf" --continuation-only
```

- **Genuine inference, manual shell.** [Continuation](../scripts/rust_continuation.py) opened `bay shell` in private Herdr. OMP had automatic tool choice with only `write` offered. A lab extension checked outside canaries, direct endpoint denial and wrong-model refusal, then started a separate OMP child. The child answered `11 × 3` with `33` in its own transcript. It did not write code or independently choose to delegate. The parent wrote `triple.py`, stopped, reopened and wrote `double.py`. The lab exported a full encrypted backup, removed the source directory and registry, forked offline with a new UUID, checked project and journal inventories, installed OMP by digest, explicitly approved Balanced and a new local model grant, then wrote `quadruple.py`. Each turn changed only its requested file. After each revocation a separate confined Python invocation checked `-7`, `0` and `13`. Native `--resume` pointed at the exact journal; earlier entries and parent links to previous assistant work survived. This proves explicit continuation, not automatic Bay selection or autonomous task planning.
- **Bay-selected conversation, scripted branch endpoint.** The broader daily run on this host binary passed controller loss, competing histories, native branch switch, encrypted checkpoint import under a fresh ID, unchanged selection and attachment hashes. Separate genuine Qwen3 turns and source-free archive inventory passed. The [CLI cases](../crates/bay-cli/tests/draft.rs) also covered wrong keys, stale approvals, paired saves, Undo and explicit recovery from ancestry. The Pi offline PTY case passed on a debug build. See [recovery instructions](reference/rust.md#encrypted-conversation-checkpoints). No guarantee for arbitrary extensions or child histories.
- **Failure and cleanup.** On an earlier build, pressure stopped inference and teardown found an unreconciled scope. This candidate passed deliberate batch-controller loss: emergency sweep verified the empty scope, retained the write and created no checkpoint. Packaged rollback passed on common-format data. Other runs, including a repeat of the broad runner after splitting the modes, stopped at the memory-pressure gate; those runs are not passes. The guard remained enabled. No personal agents or credentials were used.

**Next:** independently review candidate provenance, applicable D0–D6 results, pressure aborts and recovery. Repeat the broader runner under stable load and qualify Bay-selected real inference with the intended reviewed profile before widening use. No personal provider, Live network access or unattended work is approved.

#### Independent host checkpoints

**2026-12-17 · W5/D2/R1 · Partial · `22f3270b7`, recovery protocol `b725f18d4` · Linux x86-64 `7.3.8-1-cachyos`.** Unsigned `make rust-package` archive `5998cdc5eaa91a5a86738082a04e4d6bd29c1967b4c62c9f02b783e2a430dbaa`, extracted host `4c67be756c486e00dc7140172ca5e9705418a80ae86906082e6a728b7b96fbb5`. [Draft cases](../crates/bay-cli/tests/draft.rs) refused a changed host and missing exchange authority, allowed host-only capture with an unsupported private FIFO, preserved protection and rejected workspace operations on a missing component. Timer comparison skipped the host-only entry; ordinary rolling retention expired it. Clippy and code-shape checks passed. The first debug PTY launch was withheld by the pressure guard; packaged PTYs passed after pressure dropped.

[Offline recovery](../scripts/rust-recovery.py) booted a fresh QEMU kernel after source removal. Beginning, a private checkpoint, a pinned divergent pair and an independent host-only save matched the external inventories. Host-only extraction as a Draft failed in the guest. The private tree and restore preimage survived without reviving host authority. Guest stopped. [Storage exhaustion](../scripts/rust-storage.py) and [rollback](../scripts/rust-rollback.py) passed separately; rollback used the common workspace format, not a promise that old builds understand host-only points. Next: independent reviewer checks the restore procedure. No in-place dual-root restore or application-session capture claim.

#### Local Git observations

**2026-12-17 · D5 · Partial · `921bd5e95` · Linux x86-64 `7.3.8-1-cachyos`.** Debug `af8185308a5011bdd9dea08dfdf7d128650858e8c1676fa6e9bfc992ab6573fb`: [workspace PTYs](../scripts/rust-workspaces.py) and JSON showed non-repository, no upstream, staged plus unstaged edits counted once per path, untracked work, ahead, behind and diverged local refs. A configured clean filter returned unknown without a timestamp; removing it restored observation. A changed generation invalidated cached time. The native catalog test left the private database and control endpoint intact.

The debug [VM backup drill](../scripts/rust-vm.py) completed library recovery but hit the outer deadline during teardown. The separate native census confirmed all five registrations stopped before fixture removal. Release `52482867714bc843b25056e77171b003adb4e1dbcdb00bd2cb151d376b1f9822` passed `--case backup` including teardown, cached time equality, fork, handoff and library recovery. No server fetch, remote freshness or general release qualification. Next: release maintainer repeats these checks with the packaged host.

**2026-12-17 · W3/W7/R1/R3/X1 · Partial · `ca9fbf5af` · Linux x86-64 `7.3.8-1-cachyos`.** Debug host `5c12b6e46a5c3d8c3c428e9b91cc6f28b10bc94515a97fcd74355bced578c41e`. Offline Cargo [sealed input](../crates/bay-cli/tests/sealed.rs) tests including native age 1.4.0 passed: metadata-only preview, writer refusal, recipient and portability changes, local-only refusal, no-clobber export, independent decrypt, wrong key, substituted ciphertext and opaque group references. [Group](../crates/bay-cli/tests/groups.rs), [Draft](../crates/bay-cli/tests/draft.rs), transfer library and recovery tests passed, including selected-member recovery and authenticated inspection. The recovery socket fixture exceeded `SUN_LEN` under the long age test directory; all nine recovery cases passed with the usual short temporary path. Separate peer tests at `5c25161c3` covered a saved file, interrupted acceptance and Undo; the private Vera/PINC pair passed independently, not a distributed file-delivery proof. Clippy and DefraDB Dylint passed. Disposable inputs, recipients and registries only. Next: host API review, recipient custody, independent restore and writer fencing; no guest release, group Move or daily-use approval.

**2026-12-17 · R1/W5/W6 · Partial · `1f121db26` · Linux x86-64 `7.3.8-1-cachyos`.** Debug host `de69c69463fe1878712386a8cc8e2b74c17ccff763c39a27e6d2fb6d22aa87ed`. [Transfer tests](../crates/bay-transfer/src/workspace/tests/transfer.rs) checked 83% interruption, replay immediately before and after no-replace publication, wrong key and substituted or damaged receipts and archives. A 128 KiB payload at 1 MiB/s took at least 125 ms. No zero rate. CLI, Draft, group, transfer and recovery tests passed. Read-only directories survived on the retained side of each mode switch; purge removed private read-only data without changing an outside hard link’s permissions or following a symlink. Repeated the real Process switch and verified both backups. Independent storage and group writer handoff remain separate gates.

**X1/R2 · `178f4d374` · Partial.** [Projection sequence](reference/rust.md#transform-a-note-before-review), debug `0d48e3cf16ae8ec7722dbff6a6cebb44cd113db441bcecbd9f9540d7fba79735`, Wasmtime helper `3cd54060ab0e0a94b9531fec8a315b861c170f7e2e8c2ade159028b54e2bbe6b`. Two synthetic offline Process Drafts, module returning the first two bytes of `OK synthetic-only-details`. Task and both operator previews returned only `OK`. No receiver item before Release. Raw note, substituted module and repeated Receive refused. All 18 ordinary peer tests passed. After two pressure admission refusals, `private_pair_requires_real_vera_and_pinc` passed separately with both local helpers. This did not test transformed traffic over PINC. Next: typed file projections and reversible acceptance.

**I4/X3 · Partial.** Nine [policy boundary tests](../tools/programmable/policy/tests/boundary.rs) at `43eeb333f` passed, including offline branch withdrawal, wrong-provider and mismatched readback, pending-only retry and independent authority. The directory fixture is not a provider client. At `8bbfe1d75`, [revision qualification](../tools/programmable/revision/qualify.py) passed with separate private stores, explicit offline gates, lost reply, interrupted ancestry delivery, missing dependency, recipient change and competing proposals. No automatic release. The next provider test needs independent authenticated principals; the physical custody gate needs two devices.

**R4 · Partial · `3b1e75b09`.** Linux preview archive `2476d8f15b5eceb37bcde231653cd8990788e7114f51d95bd381b658887f528b`, extracted host `db97bfe8c1bbe2ef0db1d84d9903d79102e98c6abe0dfe92a95348b025e3d2a6`. `make rust-package` verified checksums, enrollment, terminal detach, cold reopen, history, Git, settings, folder defaults, Stop recovery, reviewed transfers and Process/OCI changes. [Rollback](../scripts/rust-rollback.py) recovered both archives and checked wrong key, replay and independent old fork. Disposable registries removed. This unsigned kit predates the newer changes above; repeat on the intended release candidate before operator review.

**2026-12-17 · W6/R1 · Partial · Linux x86-64 `7.3.8-1-cachyos`.** [Group recovery](../crates/bay-cli/tests/groups.rs) at `0fc17e8b0`, debug `83419e9d01277d680f701ea0b69e8f89cdcb2708f4c1b0b84db63a9aad42c30a`: 74 CLI and transfer cases passed. With the source registry unavailable, restored a Git tree and a plain Draft together. Git index, ignored data, current edits, private notes, empty file and both retained manifests survived. A missing final byte published no destination. Busy member and stale approval blocked capture. This does not include executable layers or authorize an ownership change.

[Mode switch](../crates/bay-cli/src/migration/mode.rs) at `aa446e802`, debug `98bd44be087687974787a1a89d4d90ef01ca94e6f8207f8f62f6bfddfe50a61c`: 71 CLI, history and reconciliation cases passed. Ten simulated root publication cuts replayed both directions; divergent files, changed Git metadata and missing Live approval were refused. A separate guarded [Process sequence](reference/rust.md#switch-where-edits-land) used `bay exec` after each switch. The first edit appeared at the original; the second remained private. The sibling canary, Beginning and both independently verified backup files survived. A high-pressure admission refusal and scope expansion error preceded the successful drill. Temporary homes removed. No real power-loss or multi-host proof.

**2026-12-17 · W5/W7/R1 · Partial · `7d257c468` · Linux x86-64 `7.3.8-1-cachyos`.** Debug `cdfc59ed738b9bc4e581aab78c73924cb259d6ae8a0eeb02e5d7d4235633ea32`. [Draft](../crates/bay-cli/tests/draft.rs), [group](../crates/bay-cli/tests/groups.rs), [adapter](../crates/bay-cli/tests/adapter.rs), broker, execution and transfer tests passed (97 cases). Verified quarantine, restore, host canary and symlink, tool pins, stale purge, name and Live collisions, grant withdrawal and repeated confirmation. Typed group inspection matched CLI JSON and rejected wrong owner, input and revision. [Transfer cases](../crates/bay-transfer/src/workspace/tests/transfer.rs) include interruption near 83%, torn writes and refusal controls. A disposable CLI export paused after five chunks, reused all five, copied six remaining chunks, verified, imported and matched the original 5 MiB file. Temporary registry removed. No writer moved. Not evidence of independent storage, grouped recovery or cross-device fencing.

**2026-12-17 · W4 · Partial · `c10f68a61` · Linux x86-64 `7.3.8-1-cachyos`.** Debug host `f2b193b479bf4133fda1c048e1d4fd484424d49a6ad2b57285bb2b2c79856622`. [Console PTY](../scripts/rust-console.py) exercised focus, periodic refresh, search, disappeared selection, frozen confirmation, stale refusal and terminal restoration. [Grace PTYs](../scripts/rust-grace.py) in a delegated scope covered detached work, start without a job, the reviewed preset, invalid durations, zero and keep overrides, re-entry, a hold marker, a blocked save, successful repair, one delayed Stop and preserved bytes with another Bay running. Frequent status requests originally postponed shutdown indefinitely; the supervisor now checks again after serving the queue. 66 CLI/profile tests passed including simulated 599/600 s boundaries, clock gaps, suspend and idle collision. [Workspace soak](../scripts/rust-workspaces.py) passed including real idle expiry, queued Stop and timed checkpoint recovery. Temporary homes removed. This is not an authenticated Gentrix client, live group transfer, hardware sleep or a 600-second wall-clock trial. Next: exercise client integration and group fencing with the host API.

**2026-12-17 · W1/W2/R3 · Partial · `749b5e13a` · Linux x86-64 `7.3.8-1-cachyos`.** Debug executable `8c411d4822a45079e1377b0ceac2c8451997a4f407c7a4ab1820d5f9842cf01a`. 63 CLI and profile tests passed. [Workspace PTYs](../scripts/rust-workspaces.py) `--soak` with Pi and runsc exercised explicit UUID opening defaults, rename, nested selection, changed directory and ambiguous mutation refusals. The foreground watcher reported drift, missing source and recovery without file text or path; untracking stopped it. Cold open warned without installation. A stale publication, symlink and hard link were refused; fixed pins stayed unchanged. Temporary homes removed. This supersedes the earlier untracked-source limitation for one managed file per local channel, not desktop notifications.

[Rebuild drill](../scripts/rust-rebuild.py) `--bay ABSOLUTE_BAY --runsc ABSOLUTE_RUNSC` passed in its own guarded scope for Process recipe changes and distinct container and gVisor toolchain images, including rollback. The initial nested scope invocation refused before testing; run the script directly. This does not establish private-kernel or cross-device parity. Next: verify grouped ownership and destination readiness separately.
**2026-12-17 · W2 · Partial · `64925a504` · Linux x86-64 `7.3.8-1-cachyos`.** Debug host `87dbe520386fb8e7e9346ac58254b1c9eb645ce8be5846119990b6990d0b4b8b`. [Workspace drill](../scripts/rust-workspaces.py) with Pi and runsc: a stopped Process Draft missed two managed Vim updates, reported pending and used its accepted copy. With the catalog withheld it reported unavailable, refused refresh and ran the approved copy offline. Restoring the catalog and approving the latest revision updated the next cold launch. Temporary registry removed. `cargo test --locked --offline -p bay-cli -p bay-profiles --lib --tests` passed 62 cases including interrupted refresh and a managed file edited after preview. The conflict preserved local bytes and lock, issued no new review ID and left no false update marker. After repair the unchanged proposal succeeded. The cold rollback drill also passed. This proves reconciliation at next use, not background notification delivery or tracking a moving host file. Those remain with W2.

**2026-12-17 · W1/W2 · Partial · `23c623b48` · Linux x86-64 `7.3.8-1-cachyos`.** Debug executable SHA-256 `75ca6298e22de0f0a3a1b0ebc68474570e6f306c64230d42f8437eae380eca21`. `cargo test --locked --offline -p bay-cli -p bay-sandbox --lib --tests` passed 61 tests; all three opt-in gVisor tests passed separately with the pinned runtime. The [Draft suite](../crates/bay-cli/tests/draft.rs) covered explicit Process enrollment and recovery under an unavailable default image, refusal without the override, invalid image combinations and individual versus follower profile approvals.

[Tool drill](../scripts/rust-tool-cost.py) `--bay target/debug/bay` in a private scope exercised two executable versions with different exit codes. A sibling retained its working version. After rollback a Trial still ran the newer version and blocked deletion. Repinning, a held workspace lock, missing registration target, symlink pin, mismatched executable, replacement inode and replay all prevented deletion. After approved pruning, a recipe without the bytes could not restore the tool; an independent artifact could. The [Trial](../scripts/rust-trials.py), [terminal](../scripts/rust-workspaces.py) with Pi and runsc, and [two-version rollback](../scripts/rust-rollback.py) drills also passed. Temporary registries removed. Supersedes the previous removal-only limitation for **explicit** single-object cleanup. No automatic garbage collection, external recipe inventory or unattended upgrade approval. Next: W2 notification and offline replay coverage. This debug build does not replace the D6 candidate.

**W1/W2 · Partial · Linux x86-64, `a9fa6a96d`.** `cargo test --locked --offline -p bay-cli --test draft --test adapter` passed 23 cases. A changed global network setting was reported without activating it. An invalid replacement made review unavailable and left the lock untouched. Two Drafts following the same managed `.vimrc` channel both reported a pending change. The first approval could not be replayed in the second Bay; only the approved copy changed. Tests used temporary registries and no real dotfiles. Group review, notification delivery and reversible tool upgrades are not qualified.

**W2 · opt-in follower review, after `d88a17623`.** The Linux [Draft test](../crates/bay-cli/tests/draft.rs) used five independent recipients. A changed head or diverged managed file invalidated confirmation before any update. A fresh approval updated two explicitly participating Drafts, preserved the diverged copy, left the individually reviewed and pinned workspaces unchanged, and could not be replayed. Adding a startup mapping produced zero eligible recipients. CLI Draft and adapter tests (24) and profile tests (10) passed, including interruption, signed release and seed preservation. This supersedes the group-review exclusion above only for the [documented data-file scope](reference/rust.md). No general group approval of executable inputs or host grants.

**W2/W4 · interactive preference review following `3c70da69e`.** Linux debug host, [workspace PTYs](../scripts/rust-workspaces.py) with Pi and runsc. A pending network change appeared in `bay -i`; Later kept Balanced, reattachment did not interrupt the shell and a subsequent cold review activated Off only after `adopt`. The run also verified full rolling retention through failed Save/Stop and the subsequent successful Stop. No hot refresh or private-kernel review is implied.

**W5 · manual merge following `7bd9e922a`.** [Transfer tests](../crates/bay-reconcile/tests/transfers.rs) exercised both Apply and Absorb with a supplied common base and hand-edited result. Wrong bases, links, oversized results, NULs, unresolved markers, unchanged choices and stale source/result were rejected. Only the destination changed, divergence remained visible and Undo worked after removing the staging directory. Ten reconciliation and 24 Draft/adapter tests passed. No automatic hunk selection or built-in editor was tested.

**W2 · tool removal after `53c280ea3`.** Two Drafts shared an ELF object. The [recipe test](../crates/bay-cli/tests/draft.rs) refused implicit removal and a mismatched tool name, removed one pin, restored it from the existing store and rejected the old approval after rollback. The other recipe stayed intact. Twenty Draft and five adapter tests passed. No deletion of shared objects or automatic pruning.

**R2/I1 · extracted `a21e53b2f`, Gents rc8 and Harbor.** The [cold model comparison](reference/rust.md#compare-signed-model-requests) passed after two host pressure interruptions (full avg10 2.43 during Harbor, then 1.52 at admission; neither counted as a grade). No guard was relaxed. Gents produced 42 under both controls; a separate model process served Harbor and a separate offline verifier graded 1. Model-route denials, revocation, canary and teardown passed. `tools/harbor/qualify.py` matched both native controls, rejected missing evidence and enforced cancellation and timeout. `scripts/rust-gents.py` verified fresh Trial identities, same-identity restart after crash and cleanup. All eight `tools/bay-wasm` protocol tests passed independently, including fuel, allocation, malformed result, timeout and import denial.

**W4 · console history following `cef256d4d`.** [Workspace PTYs](../scripts/rust-workspaces.py) opened History from a filtered list, observed protection, saved another checkpoint from a second process, reloaded without losing the initial selection, verified both saved points by ID and returned to the original filter. Inspection did not create another checkpoint.

**W4 · second terminal following `9688f4a9f`.** Workspace PTYs exercised mouse previews, click versus activation, conflicting hover and focus, Live path visibility, resize, help scrolling, blocked submission, cancellation, four separate shells and refusal of a fifth. The original writer continued editing. A separate debug-host daily run missed the 10-second manual shell prompt deadline. The packaged host passed the original deadline and the full guarded `--qwen` script including declined, accepted and stale handoffs, confined model writes, crash recovery and cold import. Archive `940b7d429d670d296c660993faa9f10348cc7e158a3c917f2cf4758723f6b160`, host `1583e7eb51dc5edb620a12df550c50f7c45c333426e4cb587932ae37112a5657` (SHA-256). The debug timeout cause was not established.

**W5 · paired reset after `fbf400d43`.** The host, Draft and retention state each changed independently after preview. Every stale reset failed without losing the old point. Fresh confirmation created one protected paired Beginning from divergent current files without copying either side over the other. Replaying that confirmation failed. Twelve history and 26 CLI Draft/adapter tests passed, including recovery during publication.

**W5 · interrupted reset, `558b38f11`.** [Publication tests](../crates/bay-history/src/publication.rs) killed the history process at index staging, rename and directory sync during both Stop and paired Reset. Reset recovery ran twice. Before rename the old history survived; after rename the new protected Beginning verified both distinct components. Neither working tree changed and a later save succeeded. Process death is not a power-loss test.

**W4 · persistent console filter following `2861ac6be`.** Workspace PTYs kept the search across stale approval, Trial discard and refresh. A no-match query cleared with Escape. The operator retried Stop after a failed Save on the same filtered Draft without retyping its name.

### Private Process Draft pilot

#### Terminal candidate

**2026-12-17 · D0–D6, W4/W5, R1/R4 · Partial · `414058ed2` · Linux x86-64 `7.3.8-1-cachyos`.** `make rust-package`, unsigned archive `4f5330a86ec7782d40be4b3637c4d103a35a98a45e7109567eed0555464f926e`, extracted host `a82561c6ca310863313b20a7e1a09979528cec81eb3d6a131c96143761436794`. Verified kit hashes and used that host throughout. Disposable registries and a private Herdr server, not the operator's sessions.

- [Terminal drill](../scripts/rust-workspaces.py) including `--soak`, Pi and runsc: reported focus loss and bracketed paste cancelled Open, Pin, Restore, Apply and Absorb. Compact, resized and modified-key Stop attempts left the writer attached. Explicit approval saved once. Idle expiry took 60.058 seconds; controller 0.00177% of one core.
- [Daily](../scripts/rust-daily.py) `--qwen3`, OMP as in the console candidate: decline, transfer and stale writer refusal, scoped Git, live expiry, unreachable endpoint, crash and native branch recovery passed. A prior debug run returned 403 on the first request. The five-second lease now runs in a separate empty Balanced Bay, outside OMP tool verification. The same client saw 200 then 403 with only one upstream call. Real nested inference and the parent edit of only `triple.py` passed three held-out cases. Branch selection used scripted replies.
- [Storage](../scripts/rust-storage.py) crossed the warning threshold after preview, refused the stale approval, preserved history at the reserve and expired exactly the reviewed points after retry. Backup, journal, lock and receipt exhaustion recovered. [Recovery](../scripts/rust-recovery.py) passed source-free import and `--reboot --active-writer` with three retained trees and synced state. [VM backup](../scripts/rust-vm.py), [rollback](../scripts/rust-rollback.py) and [independent tool reinstall](../scripts/rust-tool-cost.py) passed. This is not physical-device custody proof.
- Native/Draft first command 1.61/40.63 ms cold, Draft reattach 1.86–2.00 ms. Lab anonymous memory 51,852 → 86,628 → 50,780 KiB. [Three paired samples](../scripts/rust-cost.py), native/Draft median ms: Git 8.65/8.54, incremental compile 17.95/17.16, hash 4.31/4.44, watch replacement 0.032/0.029. Not a performance guarantee.

**Decision:** evaluation only. Release maintainer owns the independent review. Do not move personal data or enable accounts on this evidence.

#### Custody candidate

**2026-12-17 · D0–D6, W3/W5, R1/R4 · Partial · `0dc3ccde4` · Linux x86-64 `7.3.8-1-cachyos`.** `make rust-package` unsigned archive `1c5a9b59c944992aa05fe7cb9836a899dadf0276ad205f036d842c273d2b8bae`, extracted host `fa8d853dc342c165ffd7c866fccf1c382b08e4991e3065debb4c06af72986e4e`. Verified both kit hashes. Disposable registries, private Herdr, local model only.

- [Daily](../scripts/rust-daily.py) `--qwen3`, OMP as in the console candidate. One confined client received 200 before lease expiry and 403 afterward, with just one upstream request. An unavailable local service returned 502. The client could not list host history. MCP and nested OMP probes also checked outside links after changing directories. Rotation, withdrawal, Git scopes, crash recovery, branch selection, independent nested inference, automatic write and three held-out cases passed.
- [Storage](../scripts/rust-storage.py), [source-free recovery and reboot](../scripts/rust-recovery.py), [VM backup](../scripts/rust-vm.py) and [independent rollback](../scripts/rust-rollback.py) passed. The active-writer reboot preserved three retained trees and the latest synced files. This is a second kernel, not a second physical device.
- [Terminal drill](../scripts/rust-workspaces.py) with Pi, runsc and timers passed. Native/Draft first command 1.54/49.47 ms cold; Draft reattachments 1.73–2.26 ms. Lab anonymous memory 51,932 → 86,284 → 50,868 KiB. These are observations, not resource guarantees.
- Separate debug [sealed input tests](../crates/bay-cli/tests/sealed.rs) used native age. Unsafe journal storage prevented input access. Missing completion stayed unknown. Removing the output did not permit export replay. This does not prove tamper resistance or qualify a personal account.

**Decision:** evaluation only. Release maintainer owns independent inspection. A subsequent controller change needs its own qualification.

#### Console candidate

**2026-12-17 · D0–D6, W4, R1/R4 · Partial · `70ed96a97` · Linux x86-64 `7.3.8-1-cachyos`.** `make rust-package` unsigned archive `9805f1e1556b12b48d158f43bbe7f6824253312d19dede8a83a67c72d0513362`, extracted host `92a05713dc001be2817391c5097bb57e4d1db88f832dab049bc3b6de57f2246b`. Both kit hashes verified. Disposable inputs only.

- [Console](../scripts/rust-workspaces.py) with `--soak`, runsc and Pi: binding ambiguity, explicit selection, keyboard search, compact mode, focus loss, stale approval, local Git times and branch states passed. Preview distinguished a controlled primary with four extra shells from a detached job, reported busy history without waiting and left an interrupted capture untouched. [Native guest backup](../scripts/rust-vm.py) `--case backup` retained the cached Git timestamp and passed recovery and teardown.
- [Private Herdr](../scripts/rust-daily.py), same OMP digest as the [recovery candidate](#recovery-candidate), `--qwen3`: manual and automatic entry, branch recovery, controller loss, scoped Git operations, stale Apply, manual merge, Undo, and independent import passed. Scripted branch replies are separate from the real nested generation and parent edit of only `triple.py` with three held-out cases.
- [Full-disk injection](../scripts/rust-storage.py), [paired recovery and active-writer QEMU reboot](../scripts/rust-recovery.py) passed. All three retained trees and latest synced state survived the abrupt guest cut. [Cold rollback](../scripts/rust-rollback.py) using the same previous host as the recovery candidate recovered both archives in separate registries. Not a physical power-loss test.
- First command native/Draft 1.63/44.47 ms cold; three reattachments 1.73–1.97 ms. Two active Drafts: lab anonymous memory 51,728 → 87,624 → 50,676 KiB. Idle expiry 60.06 seconds, controller 0.00165% of a core. [Three paired samples](../scripts/rust-cost.py): median Git 2.56.1 8.07/7.62 ms and incremental Rust 1.85.1 17.47/15.54 ms inside the workloads. [Tool lifecycle](../scripts/rust-tool-cost.py) passed upgrade, rollback, Trial pin, prune and independent reinstall. Small local samples, not a speedup or fleet-capacity claim.

**Separate W3 result · `b36b00cd5`.** Debug `739f3dda8a76335462dadd68ad23be3d2457ab6c9d9233ffccddcf6129b60656` passed [native age 1.4.0](../crates/bay-cli/tests/sealed.rs), group and Draft cases. Rename invalidated withdrawal approval. Confirmed withdrawal survived a lost-response retry, blocked both fresh and preapproved exports, and left previously exported bytes decryptable. Not key revocation, reader isolation or protection against a registry rollback. Requalify on the next kit.

**Decision:** evaluation only. Release maintainer owns independent inspection and recovery review. No adoption of a real project or personal account.

#### Recovery candidate

**2026-12-17 · D0–D6, W3–W7, R1/R3/R4 · Partial · `e8f145f4a` · Linux x86-64 `7.3.8-1-cachyos`.** `make rust-package`, unsigned archive `648d0f979ea76f15856a578fb133d92505a0a56b3acd038b263792125f6295da`, extracted host `5fd5f25e79b63c4ce4875267f850849efea1df07e11d2c7c9044521f0a536c33`. The same extracted host ran all four drills below. Private test accounts within the fixtures, synthetic data and disposable registries only.

- **D0–D5.** [Isolated Herdr](../scripts/rust-daily.py) with OMP `1089af270361ddbd299e1a0720dc5c428cf237529cc991af968eb3c83f930f1d` and `--qwen3`: foreground interruption, selection through the console, controller loss, attachment and branch continuity, Git route separation, scoped Apply, manual merge, stale refusal, Undo and cold import passed. Branch replies used the fixture; real local inference generated a separate child transcript and the parent chose a native write to `triple.py` only. Three held-out cases passed. No subscription or arbitrary-model claim.
- **D2.** [Exhaustion](../scripts/rust-storage.py) during backup, journal, lock and receipt recovered once per interruption; [QEMU recovery](../scripts/rust-recovery.py) retained divergent paired inventories without exchange. `--reboot --active-writer` recovered three retained trees and latest synced private state after abrupt guest loss. Guests stopped. This does not establish physical power-loss or independent-device safety.
- **D6.** [PTY soak](../scripts/rust-workspaces.py) with Pi and runsc: empty run expired after 60.059 seconds while a detached writer stayed available (0.00168% controller CPU). Two active Drafts charged 51,812 → 87,696 → 50,632 KiB anonymous memory to the lab. Cold native/Draft first command 1.57/38.57 ms; three reattachments 1.63–2.10 ms. [Three paired samples](../scripts/rust-cost.py), median native/Draft milliseconds: Git 2.56.1 7.960/8.122, incremental Rust 1.85.1 16.801/16.302, empty batch with Stop 0.428/55.350. The [tool drill](../scripts/rust-tool-cost.py) verified upgrade, rollback, Trial pin, prune and independent reinstall. Small fixtures, not a fleet capacity or latency guarantee.
- **R4.** [Cold rollback](../scripts/rust-rollback.py) from `8175813ad1da3c53017e8df530d3fce7cea0f985c7e467893c03d02836e126f6` to candidate and separate old-version fork. Both archives recovered; ignored bytes, dirty Git, private home and pinned ancestry matched. Wrong key, replay and inherited authority controls passed. Never run an old controller against the upgraded registry.

**Separate development checks, not package tests.** At `d068e5e95` (debug `48c8283af400ec568ccc407ded30dcde7f16c474d70a0b805201e6dbf33f43b0`), [mode and rebuild](../scripts/rust-rebuild.py) refused stale key and destination reviews and returned to Process, container and gVisor toolchains. [Adapter](../crates/bay-cli/tests/adapter.rs) and [transfer](../crates/bay-transfer/src/workspace/tests/transfer.rs) at `91d144f76` (debug `33111a2c765c908b7a8a5bbfec9fd5d8054d2d797adc05c8d10d92cc5c26debd`) passed scoped read-only observation, lost Begin reply, staged repair and published corruption refusal. At `e8f145f4a` (debug `c797f75927c1072630de6f2b369033b9f37d106d8c1d24fe8e15b7b3a14c6a39`), [group](../crates/bay-cli/tests/groups.rs) and [recovery](../crates/bay-transfer/tests/recovery.rs) verified redacted writer overlaps and rotated archives. Old-key recovery of the new kit failed; recovery without the original registry, archive and key succeeded. Clippy and DefraDB Dylint passed. These checks do not establish local history encryption or authorize a group move.

**Decision:** evaluation only. The maintainer owns independent review and any supervised adoption. The operator must segregate unrestricted agents and verify independent backups first.

#### Cold rollback candidate

**2026-12-17 · D0–D6, W1, R1 · Partial · `ad0122e11` · Linux x86-64 `7.3.8-1-cachyos`.** `make rust-package` archive SHA-256 `61d7cd2d1b68ca8b329d06fa24442fd05435fbf6f77f7a3368502f1e82e50a8c`, extracted executable `08c98a8c21cb488fda8ab406a79214463683d868e0348e0a66bad99e790804dc`. Local unsigned kits, private homes and synthetic projects only.

- **D2/D6:** [Cold rollback drill](reference/rust.md#rehearse-an-upgrade-and-rollback) from previous host `8175813ad1da3c53017e8df530d3fce7cea0f985c7e467893c03d02836e126f6`. With the old registry and checkout withheld, the candidate recovered the dirty index, ignored and unfinished files, home and pinned history without the original grant, binding or executable entry. After a new confined edit, the old binary recovered its own pre-upgrade backup in a different registry. The candidate extracted the later backup without registering a writer. Wrong key, replay, identical binaries and incorrect host checksum refused. Disposable registries removed. Neither an in-place schema downgrade nor restoration of an account or running process.
- **D0–D5:** [Private Herdr](../scripts/rust-daily.py) `--qwen3`, OMP `1089af27…`: branch recovery, separate child generation, native parent write confined to `triple.py` with three held-out inputs, scoped Git, manual merge, stale refusal, Undo and source-free import passed. [Terminal drill](../scripts/rust-workspaces.py) `--soak` with Pi and runsc covered stale enrollment, abrupt loss, Stop retry, timer recovery and Process → Container → gVisor → Process. A changed byte limit or changed eviction order with the same visible timeline invalidated migration before backup creation.
- **D2/R1:** [Disk exhaustion](../scripts/rust-storage.py) at backup, journal, lock and receipt recovered once. [QEMU recovery](../scripts/rust-recovery.py) matched divergent paired trees without exchange; `--reboot --active-writer` retained three trees and latest synced state after abrupt guest loss. Guests stopped. Not physical power loss. [Fork regression](../crates/bay-cli/tests/draft.rs) separately covered conflicting defaults, missing and replaced storage, undersized budget without publication, inherited limit and approved unlimited override.
- **D6:** Cold command native/Draft 2.07/64.02 ms, three Draft reattachments 1.81–3.21 ms. Across two active Drafts lab anonymous memory went 51,672 → 87,560 → 51,756 KiB. Detached controller used 0.00385% of a core over 60 seconds. [Three paired samples](../scripts/rust-cost.py) native/Draft median ms: batch including Stop 0.42/52.93, Git 7.94/9.06, incremental Rust 19.09/17.42. [Tool drill](../scripts/rust-tool-cost.py) 4 MiB mutable/shared median manual save 14.80/2.70 ms. Shared object count one. Small local samples, not performance guarantees.

**Decision:** evaluation only. The maintainer must review the card and decide whether to authorize a supervised trial. No operator projects, real subscriptions, arbitrary version pairs or cross-architecture restores qualified.

#### Enrollment review candidate

**2026-12-17 · D0–D6 · Partial · `9512e8a6f` · Linux x86-64 `7.3.8-1-cachyos`.** [Private kit](reference/rust.md#build-a-private-preview-kit) built with `make rust-package`. Archive SHA-256 `99293df76a49bffed802634db21f597ff12ad4c9324a102417e85f4128f3f0a4`; extracted host SHA-256 `1a2d15f982af2a610daa89d44c70bdd696c70684a2074e85c3acd68343502c37`. Both manifest checks passed. The following runs used that extracted host, isolated registries, synthetic inputs and no personal accounts.

- **D0–D5:** [Herdr and OMP](../scripts/rust-daily.py) `--qwen3`, OMP `1089af27…`. A real child generation produced a separate transcript; the parent chose a native write and changed only `triple.py`, passing three held-out cases. Branch selection used controlled replies. Foreground interrupt, reattachment, crash recovery, Git permission separation, stale refusal, Apply, Absorb, manual merge, Undo and cold import passed. Three invalid imports were refused.
- **D0/D2:** [Workspace soak](../scripts/rust-workspaces.py) `--soak` with Pi and runsc refused all five stale enrollment prompts, passed the competing save and Stop controls and preserved the detached writer when the empty supervisor expired after 60.056 seconds. [Storage](../scripts/rust-storage.py) recovered after exhaustion during backup, journal, lock and receipt publication. [Guest recovery](../scripts/rust-recovery.py) passed with the source absent, then `--reboot --active-writer` verified three retained trees and current synchronized private state across abrupt loss. Guests stopped. Not a physical power cut or a guarantee for unsynced edits.
- **D6:** Cold command native/Draft 1.69/46.21 ms; three Draft reattachments 1.50–3.06 ms. Across two active Drafts the lab's anonymous memory went from 51,776 to 87,656 to 51,804 KiB. [Three-sample paired medians](../scripts/rust-cost.py) in ms with Rust 1.85.1 and Git 2.56.1: Git 9.631/7.888, incremental metadata 17.698/16.701, watcher replacement 0.058/0.067 and an empty batch including Stop 0.502/57.705. The private compiler home occupied 416,976,896 bytes, project 4,415,488 and history 225,280. [Shared tool comparison](../scripts/rust-tool-cost.py) `--mib 4 --samples 3`: one shared object, manual saves 2.620 and 2.833 ms versus 15.888 ms for a mutable copy. These samples distinguish startup from ongoing work, not a general speed guarantee.

The checks below on other binaries are separate. Independent review of the ordered card, operator-controlled adoption and a tested rollback decision remain open. This kit is not a signed distribution.

**2026-12-17 · D0–D5 · Partial · Linux x86-64 release host `5e2cdb723f438dd37ae3c7312432de2550da6caa25b2ac687ae7580c40f0515c`.** The [private Herdr drill](../scripts/rust-daily.py) with OMP `1089af27…` passed both with the fixture endpoint and with `--qwen3` after quiet admission. The first inference attempt stopped during weight verification (host full avg10 1.86). On retry the nested agent generated its own transcript, native automatic tool choice changed only `triple.py` and three held-out inputs passed. Branch recovery, scoped Git, manual merge and source-free encrypted import passed. No subscriptions or personal registry were involved.

The [workspace PTY drill](../scripts/rust-workspaces.py) on debug host `bed62ca7aad97bbe3b5288e40f25ff278acf2d059d5c0fd8474d13bd983d0119` rejected five changes between preview and `create`: Draft bytes, Live bytes, executable replacement, effective defaults and storage replacement. No registration or staged workspace remained. The same drill then enrolled Live and Draft and resumed Pi. All 84 CLI, history and reconciliation tests passed. A separate debug Herdr run missed the 10-second manual shell prompt; the optimized runs passed the unchanged deadline. These separate checks do not qualify one installation or replace maintainer review.

**2026-12-17 · D2/W4/W5 · Partial · Linux x86-64 debug host `94b2aee86e6df27eb33b5be1cc5242dc1ba703f766597dd517a0070905127ed1`.** This supersedes the queued Stop failure below. The guarded [workspace drill](../scripts/rust-workspaces.py) with `--soak --pi PATH --runsc PATH` passed. An abandoned connection and a status request preceded Stop while the supervisor was suspended across a real timer deadline. Status reported detached, then Stop committed exactly once with no intervening timer point. Separate supervisors saved a detached edit and recovered from a refused timer capture. Empty shutdown took 60.062 seconds; the detached terminal resumed. The 49 CLI tests and isolated stopped-save race passed. The [microVM drill](../scripts/rust-vm.py) `--case migration` first stopped at host memory pressure (full avg10 1.14, guest shutdown and cleanup confirmed); after quiet admission it passed guest edit, emergency reopen, refused capture, repair, explicit CLI Stop and return to Process. This is not a VM dashboard race test. A continuously busy control queue can delay optional timer saves.

**D2/W4/W5 · Partial · Linux x86-64 debug host `62b17515b560426fcd1ba327188f112e8550e4eb4c39addac79d0661d4df8814`.** All 49 CLI tests and the guarded [workspace PTY drill](../scripts/rust-workspaces.py) with Pi and gVisor passed, including FIFO removal on reattachment. With another terminal saving during each confirmation, **c**, **S** and **C** refused outdated approvals, the supervisor stayed available and a fresh save and stop advanced history exactly twice. Separate stopped Draft PTYs refused a stale save and admitted one retry, then passed Restore and Undo expiry review. The additional `--soak` run passed idle expiry and detached resume but failed the timer versus queued Stop assertion. Timer priority remains unqualified pending a corrected supervisor drill.

**D2/W5 · Partial · Linux x86-64 debug host `e939738676f5e99dd3401b90366021021335480b9f1392d645e2f6a7435022b7`.** `cargo test --locked --offline -p bay-cli -p bay-history -p bay-reconcile --lib --tests` passed 83 tests including [changed budget, pin membership and no-op previews](../crates/bay-cli/tests/draft.rs). In a disposable Draft with `retain=2` and `before_write=["restore"]`, save twice, edit a file, press **h r** in `bay -i` and compare the review ID with `restore POINT -n`. A third save from another terminal invalidated **Y** without touching edits. Reopening the review showed the next expiring ID, restored the older bytes and **u** returned the new bytes. This exercises a stopped workspace. Byte-budget expiry beyond the count estimate still depends on encoded size.

**W5 · Partial · Linux x86-64 debug host `c60450232b628fb6691896658ac01981a8a271a28795599941b108f2245a7d18`.** `cargo test --locked --offline -p bay-cli -p bay-history -p bay-reconcile --tests` passed 82 tests. With new pins disabled and one rolling slot, [whole and path restores](../crates/bay-cli/tests/draft.rs) retained the exact preimage; Undo recovered later work. [Interrupted restores](../crates/bay-history/src/restore.rs) reconstructed on either side of exchange kept the selected point before cutover and published one recovery point with one receipt after cutover. An [insufficient history budget](../crates/bay-history/tests/lifecycle.rs) preserved both the source and edits, then admitted a retry after the limit was lifted. Isolated History PTY denial and two shell PTY FIFO cleanup commands passed; these are not a full workspace soak or a power-loss test.

**W2/W5 · Partial · Linux x86-64 debug host `fa8eb73a1f015734392c00100a36b974894c83466db340ef1e3f823f0308cbdb`.** `cargo test --locked --offline -p bay-profiles -p bay-cli --lib --tests` passed 57 cases, including an older lock without a pinning field, profile validation, an explicit override, stale Pin approval, release of an existing pin and a cold encrypted fork without the original registry. An isolated [History PTY](../scripts/rust-workspaces.py) refused a new pin and preserved the entire list. The broader drill initially mistook replayed shell output for confirmation of FIFO removal. Its retry now requires a distinct marker and host-side absence; sustained memory pressure deferred that rerun.

**2026-12-17 · W2/W5 · Partial · Linux x86-64 debug host `2c9b2ed5a502b678ea3fb0688ce41c50290c65d62105b56de9675df6386c19ff`.** All 46 CLI, Draft and adapter tests and the [workspace PTY drill](../scripts/rust-workspaces.py) with Pi and gVisor passed. In a separate bound Draft with three rolling saves, lowering `retain` to one and choosing review on cold open displayed all three threatened IDs. Cancelling preserved the active limit, history and stopped state. [Pinning the middle point](../crates/bay-cli/tests/draft.rs) invalidated the earlier review. Fresh adoption expired nothing immediately; the next manual checkpoint removed only the two reviewed IDs. Byte-budget expiry still depends on actual encoded size.

**2026-12-17 · W5 · Partial · Linux x86-64 debug host `8ee6f3c8d7610a3aa672b3b30eb21ab039bb357fd4c4859a98ef4cf113dc3f9c`.** `cargo test --offline --locked -p bay-cli -p bay-history -p bay-reconcile --lib --tests` passed 78 cases. A competing limit invalidated a prior approval even with no expired IDs; a stale reduction preserved the threatened point. MiB/GiB/TiB and equivalent bytes yielded identical plans, invalid and overflowing quantities failed, and a fresh approval restored unlimited storage. This verifies stopped local history policy, not filesystem quotas or remote replication. Maintainer release review and independent device custody remain open.

**D0/D1 · Partial · Linux x86-64 debug host `6a47f00e8f65fffabde7dcd3cbac6334dc4b54540d48fe2d9dddab898c56124f`.** `cargo test --locked --offline -p bay-cli --tests` passed 44 cases. With a malformed sibling lock, explicit UUID emergency shutdown removed the intact controller’s scope without adding a checkpoint. Its history remained accessible while name and folder selection refused. With the workspace directory moved aside, `init` refused to recreate it, the known UUID reported missing storage, and restoring the directory recovered the original identity. These [registry cases](../crates/bay-cli/tests/draft.rs) assume surviving markers. Loss of both the registry and its storage still requires independent recovery.

**2026-12-17 · W4/W5 follow-up · `1b20d8258`, Linux x86-64 debug host.** The [workspace PTY drill](../scripts/rust-workspaces.py) with Pi and runsc passed after host pressure subsided. Earlier guarded attempts did not launch. The selected GitHub repository still showed one dirty file and one commit ahead at 80×24. Explicit Git observations agreed across `status`, `plan`, `list` and the dashboard. Manual Stop showed no automatic save, forced Stop showed one, and cancelling a rolling save left all three points in place. Separate offline PTYs covered unlimited retention and reducing the limit to one. The 42 CLI, adapter and Draft tests, Clippy and DefraDB code-shape checks passed. This is a console follow-up, not a new five-provider package result.

**2026-12-17 · combined Linux x86-64 candidate `481302cde` · evaluation only.** Archive SHA-256 `a94433d495bacaf8280d1be4d430192abfdb1cceb1fee5831a256942106353dd`, extracted `bay` SHA-256 `8175813ad1da3c53017e8df530d3fce7cea0f985c7e467893c03d02836e126f6`, kernel `7.3.8-1-cachyos`. Both packaged checksums passed. Use the [ordered test card](planning/daily-agent.md) and the linked runners below. No real account, external collaborator or user project participated.

- **D0–D5.** [Isolated Herdr and OMP](../scripts/rust-daily.py) with `--qwen3`, OMP `1089af27…`: foreground interrupt, terminal loss and reattach, native branch switching, cold resume by ID, a separately generated child transcript, scoped Git access, stale refusal, manual merges, Undo and a verified cold import passed. The automatic file tool changed only `triple.py` and passed three held-out inputs. Three invalid imports were rejected. This is a constrained tool task, not arbitrary model evaluation.
- **W4–W6.** [Terminal drill](../scripts/rust-workspaces.py) with `--soak`, Pi and runsc: both directions displayed the actual host and private hashes. Pressing the opposite confirmation key cancelled. Renaming during Absorb blocked the old approval; selecting the new name and reviewing again succeeded. Saved Apply preserved newer private edits. A queued Stop won over a timer, failed timed capture recovered, and a detached edit was checkpointed. The idle sample measured 60.063 seconds and 0.00196% of one core for the controller, 0% observed for the workload.
- **D2/R1/R4.** [Clean guest recovery](../scripts/rust-recovery.py) preserved the pre-restore tree and divergent paired inventories without granting host exchange or in-place Undo. `--reboot --active-writer` preserved three retained trees and latest synchronized private state after abrupt QEMU loss. [Storage](../scripts/rust-storage.py) refused insufficient space and recovered after backup, journal, lock and receipt exhaustion. [Controller rollback](../scripts/rust-rollback.py) from `f7859778…` to the new host, back and forward retained private work and history; mismatched digest rejected.
- **R3.** [Five-provider matrix](../scripts/rust-vm.py) `--case routes`: 20 directed changes, five same-provider reopens, 20 recovery records covering four publication boundaries apiece, and cleanup passed. The [four recovery states](../scripts/rust_routes.py) are reconstructed from real transition records, not 80 power cuts. This is cold workspace migration, not live memory transfer.
- **I/X.** The [closed Gents profile](../tools/programmable/qualify.py) returned 42 and reproduced artifact `9257e5b9…` independently. Four resident calls took 7.83 s vs 15.99 s across cold opens. [Two disposable guests](../scripts/rust-pair.py) reproduced one approved PINC projection and the same DefraDB document and version CID; the second write stayed local. Placement recovered one 3/4 grade after worker loss, expiry and decision-writer loss. Peer status remained unknown; wrong helper and revoked channel were refused on both sides. Neither two-device custody nor general application portability is qualified.
- **D6.** Cold first command: 44.99 ms Draft vs 1.62 ms native; three reattachments 1.66–1.89 ms. Two live Drafts charged 53,664 → 89,580 → 53,776 KiB anonymous memory during allocation and release. [Eleven-sample cost drill](../scripts/rust-cost.py), Git 2.56.1 and Rust 1.85.1: native → Draft medians in ms were Git 9.014 → 8.657, incremental compile 19.947 → 18.876, watcher replacement 0.055 → 0.066 and a fresh batch including Stop 0.527 → 63.052. Repeated cold batches are **not** near-native. Allocations in that fixture: project 4,415,488 bytes, private home 416,976,896, history 225,280. The private toolchain dominates, not retained edits. No automatic rollout or release approval.

**2026-12-17 · D1/D4/D5/W4/W7/R4 · `9e1094789`, Linux x86-64.** Preview archive SHA-256 `9eedcfa90e785896a39e25c2215425b8eb756def58bd9521cd6bf0328aa0bbf3`, extracted host `d3cd794d1736fff9df7f71c812202da0408184984012eb37d2dd29d84c9bcfa9`.

- [Debug CLI tests](../crates/bay-cli/tests/adapter.rs): 42 CLI, adapter and Draft cases passed. A wrong registry owner could not interrupt an adapter job. The authorized stop returned a durable cancelled receipt without a Stop checkpoint. A malformed sibling made the sweep report failure but did not prevent removal of both a CLI command scope and a concurrent Trial scope with background children. Another registry's job survived until separately stopped. These tests require responsive host controllers; a sweep does not block new launches.
- [Packaged terminal drill](../scripts/rust-workspaces.py): History → Apply cancelled cleanly, rejected a changed host after review and blocked a conflict. Confirmation copied the saved bytes, returned the reviewed receipt and preserved a newer private edit. The [rollback drill](../scripts/rust-rollback.py) retained edits, pin and rolling points across `f7859778…` → new → old → new on a stopped Process Draft. A wrong archive digest failed.
- [Extracted daily pilot](../scripts/rust-daily.py) with isolated Herdr, OMP `1089af27…` and local Qwen3: an independent child generated its own answer, the automatic tool run changed only `triple.py` and passed three held-out inputs. Native branch switching, resume after controller loss, stale Apply, scoped Git routing, merge and Undo passed. Cold import matched private notes, transcripts, Git and history; three invalid imports failed. Shell first command was 46.65 ms cold vs 1.64 ms native; three reattachments took 1.89–2.05 ms. This is one machine and one synthetic project, not a fleet or subscription qualification.

**2026-12-17 · D0–D6 evidence review · after `7eb253b3a`, Linux kit `200fa4d6…`.** Two independent agent reviews found missing assertions, not a release pass. The corrected checks ran against the same extracted host:

- [Three-boot recovery](../tests/recovery/reboot.sh) compared the complete original and extracted Beginning against a pre-enrollment inventory retained by the host. Staging changed **after** each checkpoint and differed again from the working file. Discovery left the orphaned scope and workspace inventory intact; explicit verification reconciled it, and repeating verification made no further change. Active, inactive and diskless cases passed.
- [Storage](../scripts/rust-storage.py) filled three rolling slots alongside a protected and a pinned point. All five trees independently extracted after both reserve refusal and interrupted capture. The retry expired only the oldest rolling entry. Backup, migration journal, lock and receipt exhaustion controls passed.
- [Daily pilot](../scripts/rust-daily.py) verified the actual writer's bytes and the peer's missing file. The Qwen3 child ran an explicit canary extension before answering. An otherwise valid wrong-model request received 403 and never reached the model service. Recovered branch ancestry and attachment hashes matched after switching, controller loss and explicit-ID reopen. An injected timeout in the first cleanup sweep still allowed the second registry to be swept and reported the first failure.
- [Smart HTTP](../scripts/rust_git_probe.py) used a private `git http-backend`, different synthetic authorization headers and real upload-pack and receive-pack requests. Clone matched the seed commit. Only the independent push route created the review branch. Opposite directions, another repository, direct access and revoked routes failed without reaching the upstream. Raw synthetic marker scans covered workspace files, extracted trees, lab logs and the inert import. A cross-block positive control was detected. These checks cannot rule out encoded data or qualify a real provider account.
- The same packaged [terminal drill](../scripts/rust-workspaces.py) with `--soak`, Pi and gVisor measured 60.056 seconds for idle expiry and detached resume, 0.0021% of one core for the controller and 0.0% observed for the workload. The synthetic pilot is still evaluation-only.

**2026-12-17 · D2/D6 · Linux x86-64, kit `200fa4d6…` below.** [Three independent boots](#reproduce-the-storage-and-recovery-checks) on one disposable ext4 volume passed after orderly shutdown and forced QEMU loss after `sync`. The stopped Draft kept its identity, staged and unstaged bytes, ignored and untracked files, home note and every retained checkpoint. The separate diskless drill also passed. Not evidence for unflushed changes or an active writer.

[Paired cost drill](../scripts/rust-cost.py), seven measured runs after warmup on a synthetic 4 MiB project, Git 2.56.1, private Rust 1.85.1 compiler, kernel 7.3.8-1-cachyos. Outputs matched. Times are medians, not a performance guarantee.

| Operation | Native ms | Process Draft ms |
|---|---:|---:|
| Git status | 10.202 | 8.874 |
| SHA-256 | 4.547 | 4.605 |
| Incremental Rust metadata | 18.509 | 18.417 |
| Editor rename to watcher notification | 0.053 | 0.072 |
| Launch `true` through exit, including Bay Stop | 0.497 | 61.166 |

The launch cost matters for repeated short jobs. In a separate daily pilot a cold Draft shell ran its first command in 43.36 ms; the median of three reattachments was 1.92 ms. Working files occupied 4,415,488 bytes, home including the staged compiler 416,976,896 and history 225,280. The [tool comparison](../scripts/rust-tool-cost.py) found one immutable object for two Drafts. Three-run median manual capture took 3.074 ms with the shared tool versus 16.768 ms with the same padded 4 MiB executable in the project. Neither synthetic case represents a large production repository.

**2026-12-17 · D1/D4 · same host `1c22e50b…` below, runner after `bef3490e2`.** A foreground process generated a random identifier and reported 97×31, then 104×38. Closing the actual client PTY released its writer lease. A fresh attachment saw the same process report 109×41; Ctrl-C interrupted that job and returned to the original interactive shell. The [Qwen3 pilot](reference/rust.md#reproduce-the-private-omp-pilot) also ran an offline OMP parent extension which launched a separate OMP process using the approved route. The child's unique transcript, one server generation and the parent's received answer agreed on `33`. This tests nested inference, not autonomous task delegation. The same run completed the automatic write, three independent checks and cold import.

A real pressure interruption exposed a **lab teardown bug**: the guard blocked cleanup before the second registry was recorded. Three fixture supervisors survived until their exact disposable systemd scope was identified and stopped. The runner now enters teardown before sweeping both registries. An injected guard interruption with three live supervisors verified all three socket and scope markers disappeared before either registry was removed. A subsequent real pressure stop left no matching fixture supervisor. The passing run kept the host guard enabled.

**2026-12-17 · D2/D4/D5/D6 · Linux x86-64 `19db67c29`.** Kit `200fa4d625d006bbb5c41f1c1eb2811cfdab0ab018bf2e43736fed9f316302f9`, extracted host `1c22e50baea4d89a65b7ca84fe8cb19b524a408a0484c7e2cf935c94c8f2a1c9`. [Private pilot](reference/rust.md#reproduce-the-private-omp-pilot), OMP 19.7.1 and `--qwen3`:

- OMP selected a different synthetic sibling through `/tree` and submitted the recalled prompt. New turns after controller loss through `bay -i` and after Stop via explicit ID included the preceding answer, not the competing tip. The old tip remained in the transcript. This was a real terminal with a scripted context checker. The encrypted source-free import matched Git, private notes, sessions, blobs and history. Wrong key, truncation and tampering failed.
- In a separate real inference turn the pinned Qwen3 1.7B answered `42`, called `write` without forced choice, prefill or translation and completed two coding generations. Only `triple.py` changed. After revocation its function passed three held-out inputs inside Bay. Earlier prompts produced a wrong number or extra prose, and Qwen2.5 Coder 0.5B produced fenced JSON with zero calls. This is a narrow prompt-sensitive result, not a general model recommendation. Pressure stopped earlier trials; the passing run kept the same host and scope guards.
- The same kit passed [controller rollback](../scripts/rust-rollback.py), [storage exhaustion](../scripts/rust-storage.py), [offline paired Q35 recovery](../scripts/rust-recovery.py) and [terminal checks](../scripts/rust-workspaces.py) with Pi, Process, OCI and gVisor. The PTY reader now waits for each join-menu footer before changing focus. Path Restore matched the CLI plan ID, rejected traversal, cancelled empty input and kept an unrelated edit. The labs removed disposable sources and stopped owned processes. **No rollout:** separate hardware recovery, broader foreground and worker coverage and independent review remain open.

**2026-12-17 · `1d78d6d58` · combined Linux x86-64 preview.** Archive `47c63debfa529c077e83854ae29ba76023f82c7bb7b4fefa8da8ec9ea52a7a3e`, extracted host `54d528ebb362e087eb7b34f84f23852808fbb28b132ce49cc9878c29ffc43fb4`. Package checks, historical rollback, wrong-digest refusal, storage pressure drill, private Herdr with constrained native Qwen tools and the combined two-guest drill below passed. Cold Draft command 40.46 ms; three warm median 1.92 ms versus 1.50 ms native. A disposable Live Git repository retained a byte-identical index and separate staged contents across a selected file restore and Undo. [Draft cases](../crates/bay-cli/tests/draft.rs) also rejected changed approvals, crossing hard links and Git paths, removed later additions only inside the selected subtree and compared saved pairs independently of newer edits. The [terminal exercise](../scripts/rust-workspaces.py) verified that confirming in the read-only pair comparison did not restore either side.

**2026-12-17 · X1/X2/X4 · `b6cb88c66`, extracted host `19a06be8…`.** The combined [two-guest lab](../scripts/rust-pair.py) stopped twice at host memory pressure `full avg10` 1.35% and 1.33%. A separate projection and placement run passed. Stripping private copies of the native replica (204 → 119 MiB) and placement helper (26 → 15 MiB) reduced the boot image. From a quiet baseline the combined run then passed with the original guard: approved PINC projection, identical native DefraDB document and version CID, second write kept local, exactly two worker reservations, one accepted grade after link interruption and process losses, one-shot unknown status and refusal on wrong helper and revocation. Two Q35 guests on one physical host do not qualify independent power or disk loss. The guest slot runs only the fixed grade.

**I4 · `9c25e6012`.** Seven [policy boundary tests](../tools/programmable/policy/tests/boundary.rs) passed. Literal and token scans differed on identifiers and Unicode boundaries, retained byte offsets and reported partial results. Changed content, lost provider authority, stale revision and parent withdrawal blocked release. Historical access required its own grant. This is a bounded library scan, not an indexed or semantic retrieval result.

**2026-12-17 · D2/D4/D5/R4 · `398fc13fb`.** Linux x86-64 package `13c7e2f0a1cbb8ebbb08be4c8c744f7cfef180c94a68c6fad879b547d6ad12de`, host `19a06be8e638143d0847e97a49d288920dd6cc6f9068725b4c778229317c0274`. Both checksums, the rollback drill below against `f7859778…`, wrong-digest refusal and the [storage drill](../scripts/rust-storage.py) passed. A dedicated 8 MiB tmpfs exercised noninteractive refusal, terminal Cancel and Save anyway, the hard reserve before and during capture, and out-of-space failures at backup, journal, lock and receipt. No failed capture replaced retained history. Zero available inodes was a unit case, not a full inode table. The [private Herdr pilot](../scripts/rust-daily.py) on that host passed constrained native Qwen tool use, three held-out inputs, sibling exclusion, manual merge in both directions, Undo and cold import. Cold Draft command 53.23 ms; median of three warm commands 1.69 ms versus native 1.40 ms. Not a sustained latency distribution.

**I2/X3 · separate [revision lab](../tools/programmable/revision/README.md).** Independent directories, same machine. A competing release invalidated one sibling's approval, not its bytes. An incorrect combined result failed the fixture check. A corrected result required both parents and fresh evidence. Out-of-order and duplicate delivery, missing parent, replay and rejection of the other journal's confirmation with otherwise identical inputs passed. These are local operator assertions, not authenticated peer delivery or a two-device custody test.

**2026-12-17 · R4 · controller rollback.** [Stopped Process Draft drill](../scripts/rust-rollback.py) on Linux x86-64: host `f7859778…` rejected checkpoint manifests from `8e0bc17d…` containing `explicit_stop: false`. Host `a0747670…` omits the default on new saves. Old → new → old → new passed with networking off, a cold stop and empty scope between writers, the same UUID, verified retained contents, one pin, Beginning, three rolling stops and a separate unchanged original. A wrong package digest failed before enrollment. This is **not** general downgrade support: explicit Save + Stop and records already containing the field require a compatible reader. Preserve the previous package and an independent verified pre-upgrade backup; never edit sealed manifests or start a second controller against live work.

```sh
old=6414485fe649d870d2eb1b97a0d3b632056895077e8961f44acaf05284357052
new=ff1859201f5464fb35054f8522c380b4a93a142cdbdb0aeafa69b979b0d83d9e
scripts/rust-rollback.py ".build/bay-preview-linux-x86_64-$old.tar" "$old" \
  ".build/bay-preview-linux-x86_64-$new.tar" "$new"
```

**2026-12-17 · D2/D5/D6 · Linux x86-64 after `550359a1f`.** Preview archive `f57b8ad8b9d9b776580dbd2f2ea52ffc3610e2cc08db78cdab2321d391c7b257`, host `8e0bc17d1f283cecb85fe2c0ec0115d667cd02555dde9fd336871024e6992c77`. A packaging run first hit a busy workspace during console Undo. History now runs after the Git observer exits. Package checks and extracted [workspace PTYs](../scripts/rust-workspaces.py) with `--soak`, Pi and runsc passed: cancellation and stale pin/restore reviews, Live target warning, multi-page Draft restore, Undo, and storage totals. Detached controller thread 0.00185% of one core over 60.057 s. [Private Herdr with constrained native tools](../scripts/rust-daily.py) passed on the same binary, including three held-out inputs and source-free import. Cold Draft command 45.53 ms, three warm median 1.88 ms versus 1.46 ms native. Two-Draft lab anonymous KiB 49,408 → 85,516 → 49,748. Separate [CLI tests](../crates/bay-cli/tests/draft.rs) recovered both divergent manual paired components into new directories after a cold encrypted fork without reactivating host exchange. Not an independent-machine result.

**2026-12-17 · D4 · Linux x86-64 after `8cf361be6`.** Extracted host `24e6b359…`, OMP 19.7.1, pinned Qwen2.5 Coder 0.5B. Two guarded [daily pilots](../scripts/rust-daily.py) passed, one each with `--native-tools` and `--qwen`. The former forwards llama-server responses unchanged. The lab changes the request: required tool, assistant XML opening tag, single-call stop strings, no parallel calls, 128-token limit, then no tools. It supplies no file content. Without those constraints the model produced Markdown, repeated itself or attempted multiple calls. The latter pilot translates fenced JSON. Both completed two coding generations, changed only `triple.py` in the project and passed three held-out inputs after revocation. Neither qualifies automatic tool selection, arbitrary tasks or a paid account.

**2026-12-17 · D5 · Linux x86-64 after `c1677db93`.** [Draft CLI](../crates/bay-cli/tests/draft.rs) directed receipt output to `/dev/full` after confirmation. The command failed after writing the host but before changing protection. Reconfirming the identical plan returned the original receipt without another write or promotion. Reviewed Undo restored the untouched destination. When both sides had since changed to identical new contents, protection remained unchanged and Undo refused. This simulated a lost receipt, not exhaustion of the registry disk.

**2026-12-17 · D4 · Linux x86-64 after `4f8e115da`.** Same extracted host `24e6b359…` as below. In [private Herdr](../scripts/rust-daily.py) with OMP 19.7.1, inserting records into the middle of a synthetic transcript lost the first exchange from the model request. Do not rewrite OMP history. An append-only fixture with three user turns sharing one parent passed: the cold model request included the original exchange and last sibling only. The other two remained on disk unchanged, outside the active ancestry. Controller recovery and source-free import passed. This tests a selected transcript's active leaf, not interactive switching to an older leaf or recovery from arbitrary transcript edits.

**2026-12-17 · D2/D6 · Linux x86-64 `2d345c2cb`.** Extracted archive `1bc9eaa839a4aebecf8646d4b61313d04ed56b0b14a8cb36439ee7ff5b33d933`, host `24e6b359d0da89927d571c8438e53e03fe94d597eb1fda52a66e2d98905efdae`. [PTY checks](../scripts/rust-workspaces.py) with `--soak`, runsc and Pi passed. Two Process Drafts used `on_empty="keep"` and `idle_shutdown_minutes=1`. The empty supervisor exited with an idle checkpoint. The detached primary resumed under the same supervisor and read its file. Over 60.058 s its main thread consumed 0.00219% of one core, the workload 0% at displayed precision. Not total host cost. [Private Herdr](../scripts/rust-daily.py) with Qwen on that same host binary passed scoped edits, recovery and invalid-import controls. Cold command 42.56 ms, three warm median 2.29 ms vs native 2.54 ms, whole-lab anonymous KiB 50,524 → 86,400 → 50,596. Synthetic workspaces only; no account access or operator rollout.

**2026-12-17 · D2 · Linux x86-64 after `8080e5445`.** Debug CLI `005be53542ffcd026a7c140789805f295bf1ccde5c8d5393fea4fcd79148cc2e`. [Workspace PTYs](../scripts/rust-workspaces.py) passed Manual Stop without capture, failed forced save with a still-usable shell, console cancellation and **C** with one explicit operator checkpoint. Both [KVM migration cases](../scripts/rust-vm.py) (`migration`, `qemu`) passed power interruption, unsupported FIFO refusal, repair, explicit stop and duplicate request refusal. Disposable guests cleaned up. These are not host power-loss tests.

**2026-12-17 · D6 · Linux 7.3.8-1-cachyos x86-64 after `894e856ee`.** Archive SHA-256 `ebf60a21dc47a4d10862e7e4f884de5cd5600ef0834edddc82d4b76d303940e4`, host `2283412f1a23993d27aa9883c7d1ab175ebf78c7877c2bd056b1380035bf5904`. Checksums, [workspace PTYs](../scripts/rust-workspaces.py) with runsc and Pi and [private Herdr daily](../scripts/rust-daily.py) with Qwen passed. Cold Draft command 44.69 ms. Three warm reattachments took 2.33, 1.98 and 2.11 ms (median 2.11 ms vs 1.70 ms native). The preceding D5 run's warm median was 16.95 ms. One attached shell idle for five seconds used 0.0017% of one core for the supervisor thread and 0.0000% for its workload cgroup at displayed precision. This excludes other threads, broker, terminal client and Herdr. Whole-lab anonymous KiB went 50,444 → 86,344 → 50,540. Not a sustained fleet measurement.

**2026-12-17 · D0 · Linux x86-64 after `48f31cc3c`.** 23 Draft and five adapter tests passed. Discovery left an older unmarked registry untouched. Rename invalidated the backfill review, confirmation required the new inventory, replay failed, and removing the marked workspace blocked automatic selection. Enrollment warned about Git hooks, `.envrc`, `.mcp.json` and repository `bay.toml`; the project file was copied without selecting its requested command or network setting. The synthetic host marker remained absent through Git status inspection. This does not prevent tools inside a workspace from loading project content.

**2026-12-17 · D5 · same extracted host `f7859778…` as D2 below.** The guarded [daily script](../scripts/rust-daily.py) with Qwen rejected a changed merge result in each direction, installed only the approved bytes, removed the staged result, and restored both originals via Undo. The final matched Apply preserved distinct Git indexes. Separately the history tests killed the process at staging, rename and directory sync while promoting. Reconciliation preserved either the previous Beginning or the complete pair. Repeating the library promotion with unchanged inputs and the same receipt yielded one paired point; this does not authorize reapplying a committed transfer.

**2026-12-17 · D2 · Linux 7.3.8-1-cachyos x86-64, Rust through `4b8daf18f`.** Extracted archive SHA-256 `6414485fe649d870d2eb1b97a0d3b632056895077e8961f44acaf05284357052`, host `f7859778f9fd1a7c34fa8717f3028c3862ac25cb395f5dc69a78068705bb42e3`. Both internal checksums passed. The [workspace drill](../scripts/rust-workspaces.py) waited for the capture marker, checked frozen writers and killed only the verified disposable supervisor. The previous checkpoint inventory remained exact, recovery retired the marker and a fresh shell read the latest project file and private note. The next Stop client disconnected without reading a reply. The scope disappeared and exactly one new stop sequence verified. The committed file survived Container → gVisor → Process. Pi and the [guarded Qwen and Herdr workflow](reference/rust.md#reproduce-the-private-omp-pilot) passed on this binary. These tests use disposable registries, not a power cut. Next: D5 review and promotion recovery.

**Extracted Linux preview · `a21e53b2f`.** Archive SHA-256 `6024a7afea0fc25086b1a9457f765e73360af0db6f23b3e5fcd196ff305079f5`, binary `953c34a11909195d947774f54f9db43a25ac4b8e1bc54c514d83e7da81ae50b7`. Both internal checksums passed. Workspace PTYs with Pi and runsc and the private Herdr daily test with local Qwen passed on that binary. The model wrote only `triple.py` in two generations and passed three held-out inputs; cold import matched Git, notes, transcripts and history, and rejected three invalid imports. First Draft command 49.49 ms, median warm 16.95 ms versus 1.68 ms native. With two live Drafts, whole-lab anonymous memory went 52,460 → 88,344 → 52,220 KiB. This is not per-agent overhead.

[Tool cost](../scripts/rust-tool-cost.py) on the same kit, 1 MiB padded ELF, three samples: manual checkpoint medians 2.701 ms empty, 5.348 ms mutable, 2.735 and 2.674 ms for the two shared consumers. One immutable object; both consumers refused execution after modification. Synthetic data, not a benchmark of real OMP startup. These local checks do not sign the artifact or establish production portability.

**Combined kit · Rust through `faf639ab6`**, Linux x86-64 7.3.8-1-cachyos, archive SHA-256 `da545141f68a8e90a2075f8df905ccd946a5dd00100a32b13a042fff61662d45`, host `820c7d1f3a79bd2633fd038d2379b9f9e3165e0cba2a0b1770076e1e2b68a232`. `make rust-package`, extracted checksums, the [guarded daily pilot](reference/rust.md#reproduce-the-private-omp-pilot) with `--qwen`, `rust-workspaces.py` with both Pi and runsc, `rust-storage.py` and `rust-trials.py` passed. The host now includes the history staging and console fixes. Private synthetic inputs only. This supersedes earlier kit results only for repeated cases.

- **D5:** Git-wide Apply and targeting `.git/index` refused. After Undo, ordinary Apply preserved the host-only note and Beginning. Explicit Resolve to source made project contents agree and promoted the paired checkpoint tied to that receipt. Both extracted trees matched their respective independent inventories, including distinct Git indexes. Reversing both writes retained protection and host staging.
- **D6, separate same-kit [daily pilot](../scripts/rust-daily.py) without `--qwen`:** from process creation to a unique command response, fresh Bash took 1.69 ms versus 51.39 ms for opening a stopped Draft. Three more pairs (fresh Bash versus reattaching that Draft) had medians 1.78 / 17.02 ms, maxima 1.85 / 17.03 ms. No model loading included. In two concurrent Draft shells a Python child allocated and touched 32 MiB while the other shell wrote an independent file. Whole-lab anonymous memory was 49,504 → 85,384 → 49,524 KiB before, during and after. The second shell did not see the first shell's file. Both shells stayed open through reclamation; the second cgroup disappeared after emergency stop. This is neither a per-agent footprint nor a fleet capacity result.
- **D6:** `rust-cost.py --samples 7 --sysroot "$(rustc --print sysroot)"` with the extracted host, Git 2.56.1 and rustc 1.85.1. Milliseconds, median / nearest-rank p95 after warm-up:

| Operation | Native | Process Draft |
|---|---:|---:|
| Batch including teardown | 0.486 / 0.609 | 58.831 / 62.200 |
| Git status | 8.408 / 9.203 | 8.745 / 9.178 |
| Incremental Rust metadata | 16.399 / 16.752 | 16.416 / 16.777 |
| 4 MiB hash | 4.439 / 4.527 | 4.516 / 4.669 |
| Replace through inotify delivery | 0.056 / 0.059 | 0.059 / 0.071 |

The watcher verifies each moved filename and resulting contents in a single directory, not overflow or recursive coverage. The batch measurement is not an interactive prompt. Allocated project/history/home bytes were 4,415,488 / 225,280 / 416,976,896 including a private compiler. `rust-tool-cost.py --mib 4 --samples 3` observed one shared object across two workspaces; median manual checkpoint was 16.963 ms with mutable tool data versus 2.723 ms with a shared tool. Small synthetic samples do not establish general overhead.

**D3/W3 · private `--qwen` pilot, registry and recovery kit below.** The model fixture required exactly one synthetic Authorization header from private host tmpfs. The same attached OMP shell saw HTTP 200 before rotation and 403 after replacing that input. The independent grant still worked until explicitly revoked, then returned 403. Neither denied request reached the upstream. The random marker was absent from the project, OMP journals and captured evidence; this did not examine all memory or every private-home file. The combined run also passed console recovery, selected attachment ancestry, the adapter-assisted Qwen write, isolated grading and source-free import. This kit predates the history staging and console error changes; repeat on the final candidate.

**D5/W4/R3 · Linux debug host following `3590abb55`.** [Workspace PTYs](../scripts/rust-workspaces.py) with `--runsc` and `--pi` exercised a FIFO in a detached Draft. Save and Stop each displayed the unsupported file and an action-specific failure. The primary remained reachable, its shell removed the FIFO and produced a fresh response, then Stop advanced history by one. A replayed pre-detach marker is not evidence of a new command. The same run checked stale review, dirty/ahead status, Process → container → gVisor → Process identity, private file and cold PTY continuity, plus Pi selection across two opens. Other directed routes are not covered by this run.

**D2/W5 · Linux history publication, after `1c52a53f4`.** `cargo test --locked --offline -p bay-history --lib --test lifecycle` and the CLI Draft suite passed. The [subprocess test](../crates/bay-history/src/publication.rs) kills only its own test writer after staging the synced index, after rename, and after directory sync. With retention one, extraction saw the old save before rename and the new one after. Repeating the same stop operation left exactly one new sequence, verified Beginning and latest, preserved the current work and removed the interrupted staging file and capture marker. This is process death, not power loss; the post-rename result does not guarantee durable storage before directory sync.

**D4/W4 · console and attachments, registry and recovery kit below.** The [private pilot](reference/rust.md#reproduce-the-private-omp-pilot) without `--qwen` used an actual OMP file argument to append a generated PNG to the selected conversation, then opened a newer same-folder conversation. Both journals referenced hash-verified external blobs. After deleting the input PNG the new assistant turn traced through `parentId` to the earlier response and attachment, not the decoy. After controller loss `bay -i` showed the expected UUID and dirty Git status. Cancelling Open left no reachable terminal; confirming recovered the intended conversation. The encrypted cold import preserved blob and journal inventories. A separate image-capable model request received HTTP 403; this is local attachment recovery, **not** permission to send images.

**W7/R1–2/I/X · partial local controls, same Linux host.** With the same extracted host, `scripts/rust-adapter.py` denied a wrong owner and recovered a receipt after disconnect without repeating the binary write. The [Gents example](../tools/programmable/README.md) produced 42 twice in eight resident calls with matching rebuilt artifacts and distinct checkpoints. On sources through `be6319c09`, the programmable BWF/Git profile and policy boundary tests passed (9/2/3), `bay-transfer` recovery passed nine including incremental rejection and source loss. `bay-execution`, `bay-portable`, `bay-peers` and `bay-catalog` library tests passed 45 ordinary cases. Explicit `private_` tests with the pinned helpers passed separately: native projection, unsupported release refusal and Vera/PINC peer exchange. These local controls do not certify provider migration, general application delivery, independent hardware, disconnected custody or placement.

**D4 · local coding evaluation, registry and recovery kit below.** The pinned Qwen2.5 Coder 0.5B model returned Markdown-fenced JSON rather than a native tool call. Direct OMP recorded zero calls. An example prompt led it to copy the example instead; neither result counted. Additional runs stopped on memory pressure. The [guarded `--qwen` pilot](reference/rust.md#reproduce-the-private-omp-pilot) then passed with an explicit **lab-only** protocol translator. Qwen answered `42` in 2.07 s and generated the write request and Python source itself. OMP recorded a write, two generations were observed on the coding turn and only `triple.py` changed. With both grants revoked, a separate confined Python invocation returned `[-21, 0, 39]` for three held-out inputs. Cold import matched after source removal. This tests one constrained tool, not native function calling, general task completion or production provider support. The earlier interactive worker exercise still uses scripted replies.

**2026-12-17 · registry and recovery kit** `fc521860a57486af1d989eb46967ce5e83834e9291a67bd22c90a5520d8f132b`, host `54b447305c2faaf563a948992d59920d07d66a5bb29d61ae2bd6429751bd5035`, platform below. A missing nested registration refused implicit fallback to the parent; explicit parent lookup and restored child selection passed. `emergency-stop --all` stopped two reachable supervisors even with a missing registration, returned failure naming the missing UUID, preserved saved bytes without inventing a checkpoint, handled a repeat and left a second registry's same-name supervisor reachable. Host memory pressure stopped the subsequent OMP phase (full avg10 1.14); a separate model admission was refused (1.80). Neither qualifies as an integrated pass. **No rollout.**

Standalone controls passed: [Draft tests](../crates/bay-cli/tests/draft.rs) extracted Beginning, a pinned save and three rolling saves after Restore and Undo, refused output collisions and absent host components. [Storage exhaustion](../scripts/rust-storage.py) recovered from four private tmpfs failures and [Trial promotion](../scripts/rust-trials.py) remained idempotent. The scoped broker, history lifecycle, entry, reconciliation and adapter tests passed. These do not qualify whole-machine failure or another physical device.

**Later same-kit runs after pressure cleared** (Rust through `5a7dc3dc8`): both guarded variants passed, including the expanded Herdr controls. The original writer declined one request and kept typing, approved another, and the next writer retained shell state. An old menu's request was rejected. Running OMP manually via `bay shell daily` returned to the shell and created the newer decoy without changing the configured selection. The separately extracted host Beginning and every retained Draft tree before host review matched external inventories. The additional local Qwen turn generated `42` in 2.17 s. The real editor tool call remained scripted.

**2026-12-17 · follow-up kit**, tar `2aba15e7fe45f7d02f850989fa271bb0116aebdffa5aa745a5c00c141702ac01`, extracted `bay` `f2f57ee34e2ccb7562bb7420a772f15721dc0cf62e1353ce0668babdfc6dc860`, same platform and fixtures below. Both [runner variants](reference/rust.md#reproduce-the-private-omp-pilot) passed. Missing `workspaces/` refused guided creation. Two Herdr panes reached final review together; the first opened a shell, the second refused stale approval and only one UUID existed. OMP’s own read tool returned a private random witness and failed on the host stand-in. A project-configured stdio MCP server ran the canaries before responding to initialization and tool discovery. This demonstrates confinement of a locally launched server, **not** that a project's settings are trustworthy. A sampled Qwen run incorrectly answered `44`; the local fixture now requests greedy sampling with seed 1. It produced `42` in one generation (1.69 s). The check still requires the correct answer. Earlier costs apply only to the earlier binary.

**2026-12-17 · evaluation only.** Rust code through `accc54dc1`, Linux x86-64 `7.3.8-1-cachyos`, `/tmp` on tmpfs, Bubblewrap 0.13.1, seccomp, user namespaces, delegated cgroup v2. Unprivileged synthetic projects, no user account files, personal registry, paid API, live pane or real Git remote. [Run the pilot](reference/rust.md#reproduce-the-private-omp-pilot).

| Input | SHA-256 |
|---|---|
| `make rust-package` tar | `0e6458976c68051f4da8572afeed31dbd975704fb7590cb0878a7b14e8c2d2c0` |
| Extracted `bay` | `d47623583598ba4a316fae637fd482ff8504ff04666d07e4b7465dfd07f54abc` |
| Staged standalone OMP | `105989583211dddb13a9c56c0e671f380e33f15ab7f7e4a04250e7eaa441a216` |
| Private Herdr | `14d9e8bc8b4a9e0118d77c32266f76d461f09b40342eb23752960bd89f59929d` |
| Local Qwen GGUF | `1d9614638d18024d0fbb36575a15f1302a3adf044df10345688ec4f6e1c4ff32` |

- **Admission and confinement.** Discovery did not initialize state. Noninteractive first open and cancelling at final approval left no workspace. An offline shell without OMP could not reach the fixture or broker. An approved second Draft included a staged/unstaged split, rename, deletion, ignored binary, executable, empty file, internal link and untracked files. Initial inventory matched and Beginning verified. Missing staged bytes, invalid **active lock** and child-only denial of user namespace creation each prevented a workload marker. Editing the candidate `bay.toml` alone does not disable the last approved policy.
- **Who did the work.** A loopback test server scripted the tool call and conversation markers through an approved Balanced route. Real OMP ran Bash and launched a second offline OMP RPC process. Its test extension corrected a broken doubling function and ran positive and negative assertions; an independent `bay exec` reran the test. Both probes checked the fake host secret, canary, sibling, registry, direct network and wrong-model denial. Stopping the concurrent offline shell by emergency stop preserved its edit, did not grant Apply and left the OMP terminal usable. Separately, OMP with tools disabled requested `21 × 2` through a second broker grant: Qwen generated `42` (one generation, 1.69 s including command startup). That grant was revoked. **Qwen did not decide the edit.**
- **Resume and recovery.** A watcher left without taking control. Ctrl-] and bare `bay` returned to the same scope. After Stop a second native OMP conversation was created at the same cwd. Withholding the selected transcript refused entry; restoring it and opening from a nested folder sent the original exchange with a new turn, not the decoy. After flushing newer project, index and private-home edits, SIGKILL targeted only the credential-checked controller via pidfd. No fabricated save; project inventory matched. Explicit UUID reopen showed the latest turn. Retained points verified. Stale Apply was refused; keep-both and selected Apply were undone, and Absorb brought in a host file. After encrypted export the synthetic checkout and registry were removed. Wrong key, altered bytes and truncation produced no destination. Inert import matched project, history, session trees and private note by path, mode, link target and file digest. Not a restored running agent or physical power-loss proof.
- **Failures found.** An internal link originally blocked exchange enrollment; the baseline now compares link text without allowing link transfer. Stopped OMP left daemon sockets that blocked export; only the two known Unix sockets are omitted. Regression tests cover changed link targets, regular files at socket names and unexpected sockets. The final kit passed both cases. The isolated server, model and temporary inputs were torn down.
- **Cost sample.** Same extracted binary, `scripts/rust-cost.py --samples 3` with Rust 1.85.1 and Git 2.56.1: native / Draft medians in ms were 0.43 / 55.40 for a batch including stop, 7.74 / 7.99 for Git status, 3.93 / 4.07 for hashing 4 MiB and 15.96 / 15.76 for incremental metadata compilation. `scripts/rust-tool-cost.py --mib 4 --samples 3` measured manual saves of 14.77 ms with the mutable tool vs 2.44 ms with one shared read-only object. Tiny samples, not prompt or fleet targets.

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
| Direct CLI status | With the [pinned PINC route](reference/rust.md#one-status-exchange-over-pinc), the [two-guest drill](../scripts/rust-pair.py) checks an empty Draft → committed Git tree → private untracked file → restored tree → configured clean filter. Expect `unknown → clean → dirty → clean → unknown`, distinct request IDs and no path or extra field in receipts. Both ends check substituted helpers and withdrawn routes before dialing. | Explicit one-shot commands and Vera checks on one physical host. No fetch, background service, authenticated database replica or permission to modify files. |
| Native replication | [Separate native trial](reference/rust.md#native-defradb-replication-trial) with DefraDB.rs `9c9d52ae78eb` matched the document ID and version CID in both guests. Anonymous subscription and network-operator reads were refused. One second after unsubscription only the sender had the second write. | One approved synthetic collection. No proof of long-term replay suppression, expiry across retries, multi-writer conflict handling or authorization of every discovery and history message. |

The route tests ran on the optimized kit from `1de1695` with the expanded checks in `1cda976`. The native trial in `63d1000` used separate Linux kernels, identities and stores on **one physical host**. The QEMU driver enforces a dedicated resource scope; stops triggered by memory pressure are not passes. Raw receipts stay local. Only the synthetic experiments and their outcomes are public.

### Reproduce the storage and recovery checks

**2026-12-17 · D2 · active writer, Linux x86-64 kit `200fa4d6…`.** Add `--active-writer` to the `--reboot` command below. The second boot ran a real offline `bay exec` under Bubblewrap 0.13.1 with a delegated guest cgroup. The process wrote new project and private-home files, then stayed alive. The runner checked changed hashes, a populated workload scope and a successful guest flush before killing QEMU. On the third boot Bay reported `unknown` rather than claiming a clean stop. Verification reconciled the orphaned scope record. The working tree, home, Git index, history and all three extractions matched before the next writer started. A new confined process read both recent files. No successful Stop checkpoint was invented. The no-writer and diskless controls also passed; `--active-writer` alone refused. This is a virtual power cut after `sync`, not a guarantee for unflushed buffers, hardware failure or a power loss during checkpoint publication.

**Persistent disk option.** Run `python3 -I scripts/rust-recovery.py --bay "$preview/bay" --boot "$BAY_QEMU_BOOT" --reboot` with `mkfs.ext4`, GNU `cp`, `ldconfig`, libacl and libattr available. This creates a new 512 MiB sparse file inside the private lab; it never opens a host block device. The [guest](../tests/recovery/reboot.sh) creates an offline Draft, saves a checkpoint, writes newer data and unmounts. Boot two compares independent inventories, saves another point, edits again and acknowledges `sync`. The runner kills only that QEMU process without unmounting. Boot three checks the latest working tree and Git index, private home, history, checkpoint list and every extraction. Boot IDs must differ. The original checkout must remain unchanged. The ordinary invocation remains diskless.

**R1 · paired recovery on host `54d528eb…`.** The [offline drill](../scripts/rust-recovery.py) starts with an exchange-enabled Draft, saves a pinned pair with different host and Draft contents, makes newer edits and removes both disposable source directories after encrypted export. The [guest](../tests/recovery/guest.sh) independently inventories every saved workspace tree, both saved host components and the latest private tree. It verified the host-only file stayed out of the current Draft, Apply refused, and no original host binding or active grant returned. Older packages without `checkpoint create --scope paired` and `ancestry --host` cannot run this expanded drill.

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

**W5/R1/R3 · Partial · Linux `57b6e0a74a` through `34ffc8c8f4`.** The [vault drill](../scripts/rust-vault.py) with `--storage-only` on gocryptfs 2.7.0 exported a private Draft, refused stale confirmation, published a new UUID **inside the mounted registry**, checked current files and verified both independent and inherited histories. No fork staging directories remained after exit. This was an isolated user/mount namespace, not direct host FUSE qualification. Whole-group recovery refused vault names, backing directories and nested targets.

`python3 -IB scripts/rust-workspaces.py --bay target/debug/bay --group-recovery --runsc "$BAY_RUNSC"` passed with the original registry withheld. Process, Container and gVisor retained their barriers. Single and selected-member Container forks recovered files and history without their image only when explicitly deferred. Missing images blocked execution; switching strict and deferred approvals failed both ways. Reinstalling the exact pin restored execution. Failed reviews and previews left no staging trees for a nonempty mode-0500 directory. Published permissions and content survived. No test of a physical disk failure or host crash during cleanup.

**W1/W5 · Partial · `0c9e0f715a`.** Fifteen group and three trash cases passed. A membership change invalidated quarantine or removal approval, removing a selection invalidated an earlier purge approval, and recreating the group name did not revive its removal approval. Both members' checkpoint histories verified after restoration.

**W2/W4 · Partial · `da905bf62e`.** On a disposable session bus, a foreground watcher sent only generic source-changed and source-unavailable messages. Another edit while already changed emitted no additional desktop alert. Current and untrack were silent on the bus. No channel, path, destination, workspace or fixture text appeared in either payload. A nonlocal bus address was refused while terminal output continued. This checked the real D-Bus messages, not a desktop shell’s display or lock-screen policy. `scripts/rust-workspaces.py --joining` on `80dd5569d6` exercised paged help, pointer preview, paste, focus loss, PTY resize, shell capacity, detach and Live restore.

**W1/W4 · Partial · Linux `efe6fa5f6d`.** `python3 -IB scripts/rust-workspaces.py --bay target/debug/bay --enrollment` drove a real terminal. Reviewed private copy, exchange-enabled Draft and offline Live, verified Beginning, and created folderless Drafts from already bound folders without changing the original selection. Unknown choices cancelled. Competing creation, changed settings, source, executable and storage refused. Bare first open retained the private-copy prompt. CLI and Draft tests passed (83), as did Clippy and the selected Defra rules.

**W3 · Partial · Linux Process `74d6c2ddb1`.** Broker and Draft tests (86), `scripts/rust-routes.py` and a confined `curl` against an isolated HTTP witness passed. The exact 16 MiB package matched its pin. Empty and over-limit downloads produced no file. Changed pin, missing approval and credentials refused; revocation prevented another upstream request. Broker tests also rejected a wrong digest, partial, encoded, redirected and truncated replies and guest path, method, range and query changes. No package registry, package install or third-party account involved.

**W5/R1 · Partial · encrypted registry `caf7c59583`, recovery driver `e7169b1799`.** Linux x86-64. Stripped debug Bay SHA-256 `78923b264057575abc5da02e295b61e9ccf222540e25a55a205f1f067bf2dae8`; gocryptfs 2.7.0 `92ddfe570c14bae9f1f159751dd028ca0af7a302a45939092bc0d3fa27ef4840`. Private synthetic fixtures only.

```sh
unshare -mn --map-current-user --keep-caps -- python3 -IB scripts/rust-vault.py \
  --storage-only --bay "$bay" --gocryptfs "$provider"
python3 -IB scripts/rust-recovery.py --bay "$bay" --reboot --vault "$provider" --after-stop minimal
python3 -IB scripts/rust-recovery.py --bay "$bay" --reboot --vault "$provider" --active-writer
python3 -IB scripts/rust-recovery.py --bay "$bay" --reboot --vault "$provider" --after-stop minimal --guest-omp "$omp"
```

- Direct host FUSE mount refused (`EPERM`). In the isolated mount namespace Bay ran with capabilities dropped. Wrong passphrase, locked init, nested mount, bind alias, backing-directory enrollment and plaintext filenames refused. The single-ID map hid the root owner of `/usr`; Process execution correctly refused. A host fixture edit, password change, denial of the old password and extraction from a copied encrypted registry with the source withheld passed. No plaintext test markers or names found in backing data. Password change is not data-key rotation.
- Three guarded, networkless Q35 drills used a separate Linux 6.18.67 kernel and unprivileged Process writer on ext4 with the encrypted mount. No host share. Minimal Stop immediately followed by QEMU loss retained both dirty roots and four verified trees with Bash and separately with the pinned offline OMP extension. OMP reopened from its saved tool without the original binary. Active loss after sync retained both writes and three verified trees. Plain Manual Stop control retained three. Guest disks and per-drill random unlock material were disposable. No inference, unsynced encrypted write guarantee, ordinary host mount approval, independent hardware or production nomination.

**X1/I4 · Partial · `79f20ce8f4` / `068ebe7ff1`.** `cargo test --offline --locked -p bay-peers --lib` passed 24 tests. The additional `-- --ignored --exact tests::private_pair_requires_real_vera_and_pinc` passed with the optional real helpers. Consent tests covered withdrawal during preview, checkpoint and signed receipt work, expiry and stale direct-route revisions. The programmable policy crate's `--test boundary` passed 12 cases including mismatched downstream identity and retry. These are local checks, not disconnected-device custody.

**W5/R1 · Partial · Linux Process Draft `b18b447f5b`.** `cargo test --locked --offline -p bay-cli --test draft managed_session_round_trip` verified three retained Pi sessions using an exported managed key and an explicit key after withholding the local custody directory. No key was installed. Missing or swapped keys, a bad managed copy despite a valid local key, single-kind histories and incompatible options refused mixed verification. The full Draft and CLI unit tests passed (83). This checks conversation recovery keys, not whole-store encryption, archive restoration or independent hardware.

**W1/W4 · Partial · Linux Process Draft `4b815f25df`.** The 80×24 `scripts/rust-routes.py --bay target/debug/bay` drill now also exercises **u**. Deferral kept the original approval. Replacing the proposed retention count between `review` and `adopt` expired the review without updating the lock. A new review adopted the replacement while stopped. No launcher or service started. Full review intentionally prints arguments and paths on the host terminal; the **i** summary remains redacted. This is per-workspace adoption, not a global approval or a real-user pilot.

**W1/W3/W4 · Partial · Linux Process Draft, `949f48a80d`.** Run `python3 -IB scripts/rust-routes.py --bay target/debug/bay` after building the CLI. Two disposable registrations in an 80×24 PTY: inspected eligible, withheld and offline routes without exposing credentials or launching either workspace. Compared a pending retention override with its source; the changed entry argument stayed hidden. Duplicate and invalid names failed. Cancel preserved preferences. A competing CLI rename invalidated the pending review; a new review kept the selected UUID after the name changed under a search filter. Terminal settings restored on exit. The CLI and Draft tests passed (83); Clippy and the selected Defra rules passed. This does not qualify editing policy in the console or a live rename.

**W3 · Partial · Linux Process Draft, `92871f6459`.** Run the `account_grants_bind_each_workspace_to_one_private_operation_and_revision` Draft test. Two independent grants shared a synthetic host binding, not permission. Replacement withheld both. Wrong model, elevated lifetime, push with fetch authority, alternate URL, invalid permissions and stale confirmation failed. In a separate disposable run a loopback HTTP witness received the approved synthetic Authorization value instead of the caller's, then no second request after account removal. No real subscription, renewal or package access tested. Broker and Draft tests passed (85). Revoke withheld routes and review new bindings per workspace.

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

[Design gates](design/portable-workspaces.md). On 2026-12-16 a disposable experimental build demonstrated all six directed migrations among Process, a restricted OCI userspace and gVisor. The separate five-by-five data probe included microsandbox and a minimal QEMU Q35 guest. **25 payload round trips do not qualify 25 migrations.** Four full-VM outbound routes had no Bay adapter to call. The full VM booted a disposable initramfs, not a persistent development workstation.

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

With the same reviewed model, Herdr and MSB fixtures, the pinned public Defra bundle (see **Fixture root** below) and a separately built Session Map, run the following. Replace the example sibling path with your actual executable:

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

This single-project protocol uses the **same** OMP image, public Defra bundle and native conversation for both runtimes. It never opens a personal registry, forwards an SSH agent, or runs the agent on the bare host. It is not a 25-project launcher.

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
