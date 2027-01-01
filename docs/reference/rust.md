# Bay on Linux · Rust preview

Start with a **disposable, synthetic project**. This is a separate binary from the [Go release](../getting-started.md). Don't point it at your personal registry. Keep a separate backup. A Draft protects the original, not the copy you allow an agent to edit. The host operator and other unrestricted processes under that account are trusted.

**Before opening a terminal:** [choose the operator account](../operator-boundaries.md#before-opening-a-rust-bay-from-herdr). Keep the registry, keys, originals and trusted terminal under that account. If you still run unconfined agents, keep them under a separate low-authority login and separate desktop session or on another machine. A different `BAY_HOME` is for organizing state, not isolating same-UID programs.

### Require a separate start signature (optional, Rust registry)

Before opening a restored project, check `bay plan --id UUID` or press
**p** in `bay -i`. Compare both fingerprints against a trusted copy.
`operator.start` and `operator.settings` each report `off` (no key),
`configured` (SHA-256 of the 32 raw Ed25519 public-key bytes), or
`unavailable` (cannot validate the file). A configured key does not
prove the signer is online. Missing keys do **not** enforce approval.

With **all Bays stopped**, install an Ed25519 **public** key as a private,
single-link regular file `$BAY_HOME/operator-start.pem` (mode `0600`).
Only do this in a dedicated Rust registry. Keep the private key on the
separate trusted signer. Do not use a production identity in a rehearsal.

```sh
# Trusted signer only. Protect the key and choose a passphrase at the prompt.
umask 077
openssl genpkey -algorithm Ed25519 -aes-256-cbc -out operator.key
openssl pkey -in operator.key -pubout -out operator.pub
# Transfer just operator.pub to the trusted Bay operator, then on the Bay host:
install -m 600 operator.pub "$BAY_HOME/operator-start.pem"
bay start --id "$workspace_uuid"
```

Check the challenge on the trusted host. It names the Linux UID, workspace
UUID, generation, settings and key digest, action, launch digest and one-use
nonce. `supervisor` authorizes a run under that configuration, **not** an
individual entry, shell or command within it. `exec` binds the exact argument
array by digest. Only sign launches you initiated and independently checked.
On the signer, copy the single `bay-start-v1:…` line into `read`:

```sh
IFS= read -r challenge
printf %s "$challenge" > request
openssl pkeyutl -sign -rawin -inkey operator.key -in request | od -An -v -tx1 | tr -d ' \n'
printf '\n'
```

Return only the 128 hex digits to the original terminal within 90 seconds.
Empty Enter cancels. A new attempt needs a new signature. Stop and revoke
do not require one. Warm joins do not reauthenticate. Process, Container
and gVisor use this gate. Without a trusted line-mode terminal, cold starts
fail. Adapter and Trial execution, VM starts, VM reentry and migration
qualification boots are refused under this policy. Stop and VM recovery
can still use a maintenance boot. This is not a gate on file operations,
cloning, configuration edits, standalone tools or legacy Go VMs.

**Trust boundary:** possession of the key is not proof of a human touch.
This is an extra check for a trusted host account, not protection from an
unrestricted same-UID process. The registry owner can remove or replace the
public file while stopped. An absent file means no gate; a broken file
refuses starts. Keep an independent copy and reinstall before opening
restored work in another registry. No start signature is persisted.

### Require signatures for just one workspace

On the trusted host, with the workspace stopped, prefix either public-key
filename with the canonical workspace UUID and a dot. For example:

```sh
install -m 600 operator.pub "$BAY_HOME/$workspace_uuid.operator-start.pem"
install -m 600 approver.pub "$BAY_HOME/$workspace_uuid.operator-settings.pem"
bay plan --id "$workspace_uuid"
```

The two controls are independent. A UUID key follows renames, **not**
new forks. A Trial cannot run unattended if **either** its own UUID or
the parent has a start requirement. This includes Trials created before
the parent acquired a key. The denial receipt remains after the gate is
removed; a new operation ID is required. A workspace-specific key cannot
disable or override a registry-wide requirement.
If both files exist for the same action they must identify the same key;
a disagreement or unreadable file blocks that action. Stop, withdrawal
and warm Process joins remain available. Back these public pins up
separately, outside the project. Reinstall and check the effective
fingerprints after restoring to a different host.

`bay trial inspect UUID` and `bay trial list` report `start_policy.parent`
and `start_policy.trial`. Either `required` or `unavailable` blocks a new
unattended launch. Two `off` values say nothing about expiry, promotion,
tool pins or other admission checks. In `bay -i`, select the parent and
press **t** to see which start policy blocks a Trial. A new requirement
does not terminate a running Trial.

### Compare the operator pins after recovery

On the trusted host, keep the inventory and its `sha256` in separate
trusted storage. Before reopening the same registry, compare it:

```sh
bay operator inventory
bay operator inventory --expect "$saved_inventory_sha256"
```

The report separates registry pins from per-workspace pins. A `null`
workspace value means **no local pin**, not that a registry requirement
is off. Adding or losing even a redundant local pin changes the digest.
The digest covers the registry owner, non-trashed workspace UUIDs
(including those awaiting registration backfill) and both sets of
public key fingerprints. It does not attest that registration markers
are present. Renaming a Bay doesn't
change it; a fork, enrollment or move to trash does. Compare intentional
differences manually before replacing your reference. Malformed or
conflicting pins fail the command. A mismatch never installs or removes
a key, and `--expect` prints no inventory on mismatch.

This is not a backup, signature or startup gate. It excludes Trials,
retired workspaces, legacy guests and unbound key files. It does not
check the workspace contents, signer availability or launch readiness.
For an individual workspace use `bay plan --id UUID`.

**Moving to a fresh registry or fork?** Compare just the two effective
signing roles. On the source host, record the `sha256` and both
fingerprints independently. On the destination, check the new UUID
against the transfer receipt first, then compare **before opening**:

```sh
bay operator inventory --effective "$source_uuid"
bay operator inventory --effective "$destination_uuid" --expect "$saved_effective_sha256"
```

The effective digest ignores UUID, registry owner, other workspaces and
whether a requirement is local or inherited. It distinguishes Start from
Settings and includes disabled roles (`null`). Two entirely unprotected
Bays match. This is not an identity or archive check, nor does it install
the original host's keys. A missing gate, different signer or conflicting
pin refuses comparison. Use the full inventory for same-registry recovery.
An unrelated missing Bay does not block this targeted check, but still
blocks a complete inventory.

### Install, rotate or remove a workspace signing key

Use a trusted host terminal. Stop the Bay. For a settings change,
unschedule recurring Git uploads first. Use a private (`0600`) standalone
**public** Ed25519 PEM outside the project. Never give Bay the private key.

```sh
bay operator settings --id "$workspace_uuid" --public-key "$PWD/approver.pub" -n
bay operator settings --id "$workspace_uuid" --public-key "$PWD/approver.pub" --confirm "$plan_id"
bay operator start --id "$workspace_uuid" --public-key "$PWD/start.pub" -n
bay operator start --id "$workspace_uuid" --public-key "$PWD/start.pub" --confirm "$start_plan_id"
bay plan --id "$workspace_uuid"
```

Check `current_sha256`, `next_sha256` and the ordered `signatures`
against your own copies. Sign each fresh `bay-settings-v1` line as
above, checking the exact plan ID, target and role. The current settings
approver goes first, then the current start signer if changing Start
and different, then the replacement proves possession. Initial setup
without a settings key still requires the new signer. To remove a gate,
replace `--public-key FILE` with `--disable`; review and sign again.
There is no replacement prompt for removal. These commands cannot change
registry-wide keys. If publication is **unconfirmed**, do not assume
the previous key survived: a directory flush may have failed after the
change. Check storage and `bay plan --id "$workspace_uuid"` before
opening the Bay. **Committed but output failed** means the change was
saved. Check the target's fingerprint or `off` state rather than
replaying confirmation. This does not protect against manual edits by
the registry owner.

### Require a separate settings signature

Install an Ed25519 public key in `$BAY_HOME/operator-settings.pem` with
the same private permissions. This check is independent of start approval.
Use a separate key for a different approver. Preview with `bay config
refresh -n` or `bay config recover -n` as usual; a preview needs no key.
On confirmation, verify the UUID, current generation, `adopt` or `recover`
action and exact review ID in the `bay-settings-v1:` challenge. Sign the
line as above. A start signature cannot approve a settings change.

This covers preferences and profile revisions adopted by refresh, including
interactive adoption on Open and each individual follower. An earlier
follower can already be updated when a later approval fails. Recheck
the remaining review set. A peer public key adopted through `config
refresh` is part of the signed settings. Creating the identity is separate.

**Restoring a managed file.** A Settings key also gates
`bay profile repair`. With a key, **M** in `bay -i` directs you to the
host instead of accepting a second **Y**. Use `bay profile status --files`
in a private terminal to identify the target. Preview `bay profile repair
./PATH --id UUID -n`. Compare `settings_sha256`, destination, installed
revision and recovery location. Replace `-n` with `--confirm PLAN` and
sign `profile-repair`. A changed private copy, recovery number or key
requires a new review. If output is lost, inspect `profile status --files`
and `profile status --recovery` before doing anything else.

**Changing what reopens.** On stopped host-managed Bays, the Settings
key gates `entry select` and `entry reset`, including named one-shot
commands. Without that key, the direct forms still work. To preview
either way, append `-n`. Check `settings_sha256`, `previous` and the
effect. For commands, `scope` lists all approved presets sharing this
receipt and whether the default also shares it. Reset affects them all.
The preview binds but hides arguments and working directories. Use the
`inspect_private` command on a trusted terminal to check the active
definition even if `entry status` fails. `unverified` means the prior record
could not be read reliably, **not** that the command never ran. For example:

```sh
bay entry select "$conversation" -n
read -r plan
bay entry select "$conversation" --confirm "$plan"
bay entry status
```

Sign `entry-select` or `entry-reset` with the reviewed ID. Selection
checks the named journal for the configured OMP or Pi entry. A moved
or replaced file needs fresh review. This checks file identity and
launch metadata, not the authenticity of the conversation. Stop external
writers. A reset forgets the selection without deleting conversations.

For `bay entry reset --entry hello -n`, inspect the prior result with
`bay entry status --entry hello` and check the files. Reset can make
a command run **again** even after an uncertain exit. Use the same
arguments with `--confirm PLAN` instead of `-n`. A changed claim or
witness invalidates the review. After interruption, inspect status again
before opening. Neither command launches anything, repairs pending
history nor authorizes a cold start.

The sender's Settings key also gates `bay peer release --confirm`.
Compare `peer-release` and the exact plan ID with your independent
`bay peer --id "$sender" release "$receiver" "$exchange" -n` review.
The ID binds both endpoint revisions, channel, sealed payload and expiry.
Preparing a private offer does not send it. The prompt does not hold
peer locks: another terminal can still cancel or pause. A signature
doesn't bypass those decisions, authorize receipt or permit a file import.
This gate does not sign automatic paired-device status packets.

The receiving Bay's own Settings key covers `accept-file` and
`accept-change`. Check the receiver UUID, `peer-accept-file` or
`peer-accept-change` and its **local** plan ID. A release signature
cannot approve the write, even with the same signer on both Bays.
A racing edit can invalidate the plan while you're signing. Preview
again and check the new effect, especially for Live replacements and
deletions. Viewing, declining and withdrawing offers need no signature.

The same settings key covers `mode`, `migrate`, `remap` and `exchange
enable`. Compare the challenge to the plan ID from your own preview
before signing. The normal file and destination checks still run after
signing. A changed target needs a new preview and signature. Live still
requires `--approve-live`; a signature does not replace that choice.

Changing installed workload tools also uses the Settings key. Verify
`settings_sha256`, `installed`, `proposed` and the plan ID from your own
preview. The signed action is `recipe-add`, `recipe-replace`,
`recipe-remove` or `recipe` for a complete installation. Revoke service
grants first. Changing a key invalidates a pending tool review, even
when removing the signature requirement. Inspecting or bundling the
existing tools does not activate new code and needs no signature.
After a lost reply compare `bay recipe --id UUID` with the proposed pins.
If Bay reports a **visible** change but failed storage sync, keep that Bay
stopped. Check the filesystem before relying on the new pins: visibility
does not prove durability. A **committed** change with failed output needs
inspection, not another confirmation. Both messages give the exact UUID.

The Settings key also covers `sealed capture`, `sealed export` and
`kit export` (including kits with no sealed inputs). Check
`review.settings_sha256` and sign `sealed-capture`, `sealed-export` or
`kit-export` with the exact plan ID. The kit's own signing key still
authenticates the artifact, not your authority to export it. A changed
source, destination or approver requires a fresh review. Failed operator
authentication happens before the disclosure audit begins. Withdrawal
remains available without a signature. Key verification and record
validation use `sealed-verify` and `sealed-validate`. For signed
validation, use `--record` so stdin remains available for the signer.

**Raw conversation key backups.** Check `review.approval` on
`bay checkpoint key --out ... -n` and sign `key-export` for that plan.
For `--ancestry`, check both the current and source UUIDs and Settings
fingerprints. A shared signer approves once. A different source signer
must also sign `key-export-source` for the same plan using the original
registration. If only the source has a signer, only that signature is
required. A separate source approval needs its registration available
locally. A changed signer invalidates the preview. These approvals govern
Bay's export command; they cannot prevent direct access by a host user
who can already read the registry.

**Changing local conversation keys.** The same Settings gate covers
`checkpoint key recover` (`key-recover`) and `checkpoint key rotate`
(`key-rotate`). Check `review.approval.settings_sha256` and the paths
before signing. An interrupted rotation requires a fresh preview and
approval with the same backup pair, even if the new key is installed.
Keep the signing capability separate from the registry. If it becomes
unavailable, you can still verify a checkpoint with its external
`--key` without reinstalling that key.

Under this settings gate, all `bay policy grant-model`, `grant-git` and
`grant-package` commands require a preview and signed `grant` confirmation,
including direct URLs on Balanced. Compare the ID against the exact endpoint,
operation, scope and TTL in your own preview. The signature does not grant a
running process access or reveal an account credential.
A grant review and its signature are valid only on the boot that
created the review. After restarting the host, discard unused approvals
and sign a new preview. The host's boot ID is not displayed.

For Git WIP, sign `wip-publish` for a single reviewed bundle or
`wip-schedule` to authorize **future changed trees**. The latter allows
unattended ticks. At upload time Bay checks the current settings key
against the schedule, including whether a key was present at all. A
mismatch pauses the upload and leaves the local save intact. Review a
replacement schedule after changing the key. Explicitly unschedule first
to permanently withdraw authority: putting the previous key back before
a tick does not revoke anything.
Both one-shot and scheduled uploads recheck the admitted key before
each Git HTTP request. A key change during discovery blocks the pack
upload. Once a request is sent, cancellation cannot retract it: inspect
the remote ref before considering a replacement.

`wip unschedule`, `policy revoke`, `exchange disable`, Stop and peer pause
remain available without signing. Initial enrollment and editing
the host key files are **not** covered. The same trusted-account boundary
applies.

### Which executable do I need?

`bay --help` lists commands. Narrow the list with `bay help checkpoint`,
`bay checkpoint extract -h` or `bay help checkpoint key rotate`.
Use command words only, without a workspace name or other arguments.
An unknown command or help topic exits with status 2 before looking up
`BAY_HOME`. Don't initialize a registry to fix a typo. After `--`, help
belongs to the program inside Bay: `bay exec demo -- git --help` runs Git.

Copying a folder into a Draft, switching Live to Draft and promoting a
Trial need GNU coreutils at `/usr/bin/cp` **on the host**. Review checks
for an executable file without running it. Actual copying needs archive,
one-filesystem and automatic reflink support; an ordinary copy is used
where reflinks aren't available. A failed copy doesn't switch to Live.
Empty enrollment and Live enrollment don't need this helper.

For a Process shell, build **only the Rust host**. `make build` is the separate Go microVM workflow. No guest image, Go, KVM, OMP or model service is required to try the Rust shell. On unprivileged x86-64 Linux, check the pinned Rust 1.85.1 compiler from the checkout (not just `cargo --version`), Bubblewrap 0.13.1, user namespaces, cgroup v2 and the seccomp development files (`libseccomp-dev` and `pkg-config` on Debian). Managed wrappers may select their own compiler.

```bash
(
  set -e
  rustc --version
  /usr/bin/bwrap --version
  pkg-config --modversion libseccomp
  test -f /sys/fs/cgroup/cgroup.controllers
  cargo build --locked -p bay-cli --bin bay
  cli="$PWD/target/debug/bay"
  "$cli" --version
  lab=$(mktemp -d)
  export BAY_HOME="$lab/state"
  "$cli" init
  "$cli" enroll example --empty --network off --yes
  systemd-run --user --scope -q -p Delegate=yes "$cli" exec example -- pwd
)
```

Expect the **Rust preview** version and `/work/repo` in the disposable workspace. A failing admission check is not permission to launch an unrestricted shell. If the registry isn't found, check `BAY_HOME` and the mount before initializing anything. `bay init` is for a **new** registry, not a recovery operation. See [First open](#first-open--draft-mode--copy-workspace) to use an existing folder instead.

Use a physical path without symlink components for `BAY_HOME`. If `bay init`
completes but its reply is lost, keep that same path and run `bay owner`
to read the existing identity without initializing anything.

## Build a private preview kit

Use a trusted checkout with the prerequisites below. Run `cargo fetch --locked --target x86_64-unknown-linux-gnu`, install the `x86_64-unknown-linux-musl` Rust target and run `scripts/rust-guest-image.py --fetch` once. For an authorized build use a dedicated scope:

```sh
systemd-run --user --scope -q -p Delegate=yes -p MemoryMax=10G \
  -p MemorySwapMax=0 -p TasksMax=2048 make rust-package
```

The build produces the optimized GNU/Linux host and paired musl guest image offline. Verification and extraction do not execute the kit. Before even `bay version`, the [resource guard](#guarded-development-rehearsals) must admit the smoke test. It checks an empty registry, rechecks resources and exercises Process and Container terminals, including loss of the controller. Initial admission refusal stops the packaging script with 125. A failed recheck after launch is a test failure, not a deferral. Make reports a failed recipe in both cases, not necessarily the same exit code. Do not retry a blocked run or count a staged digest as success. Only a successful smoke permits publication of the tarball. No KVM or Go is needed to package. This never replaces an installed CLI.

```sh
# Obtain all three pins independently of the download.
parent=$(mktemp -d) || exit 1
preview="$parent/kit"
python3 -I scripts/rust-verify-kit.py "$kit" --archive-sha256 "$expected_sha256" \
  --host-sha256 "$host_sha256" --guest-sha256 "$guest_sha256" --out "$preview" || exit 1
export BAY_HOME="$parent/state"
"$preview/bay" init
```

A digest is not a signature. This is a local qualification artifact, not a public distribution. The host still needs compatible system libraries and confinement tools. The image does not include the host VM runtime. For optional providers use the [guarded workspace entry](#guarded-development-rehearsals) with `--runsc "$BAY_RUNSC"` or `scripts/rust-vm.py --bay "$preview/bay" --image "$preview/shell.tar"`.

### Guarded development rehearsals

**Do not run `rust-workspaces.py` or `rust-clone.py` directly.** These
pinned scripts have **no intrinsic resource admission**. The wrapper
below protects only commands launched through it. It does not change
historical evidence or authorize held controls. The [package smoke
test](#build-a-private-preview-kit) owns a separate guard covering both
the initial probes and the workspace drill, not compilation.

For a separately authorized, disposable Linux test, select **one**
drill. Use `workspaces` with `--enrollment` for setup only, or `clone`
with no extra flags for the synthetic loopback Git test. Never chain
attempts after a refusal.

```sh
systemd-run --user --scope -q -p Delegate=yes -p MemoryMax=10G \
  -p MemorySwapMax=0 -p TasksMax=2048 \
  python3 -IB scripts/rust_rehearsal.py workspaces --bay "$preview/bay" --enrollment
```

Only `--help` alone skips admission. The direct Herdr, tmux, Zellij,
console, palette, stalled-client, WIP recovery and routes rehearsals use that same
in-process check at their command-line entry points. Run each in its own
dedicated scope with the same limits. Exit **125** means no admission,
not a pass. Stop on **any** nonzero result, keep failure evidence private
and check cleanup. Never assume `set -e` or a scope alone checks pressure.

Imported helpers do not start another monitor. The enclosing runner
must own admission. The daily, review, rebuild and VM paths supply their
own guards. For the other standalone callers below, substitute a drill
name for `workspaces` in the scoped command above, keep `--bay HOST`
first (`--candidate HOST` for rollback) and replace `--enrollment` with the drill's own flags. Use
`python3 -IB scripts/rust_rehearsal.py DRILL --help` to inspect them.

| Drill | What it exercises |
|---|---|
| `entry-exit`, `folder-open`, `gents-entry` | Launch, return to a bound folder, or start the Gents preset |
| `grace`, `operator` | Supervisor shutdown or operator approval |
| `restricted`, `rolling` | Restricted network policy or checkpoint retention |
| `trials`, `wip-publish` | Delegated trials or Git publication |
| `cold-handoff`, `rollback` | Two-operator transfer or restore into an earlier release |

Their original `rust-DRILL.py` commands remain **unguarded**. The
wrapper provides resource admission and monitoring, not proof of
cleanup. Check the private scope and registry after any interruption.

**Check an independent rebuild.** Use a trusted source revision and the matching compiler, linker, dependency locks and guest inputs. Build in a separate checkout with empty target directories. Run the same verifier on the rebuilt tarball with the original trusted pins, omitting `--out` for a read-only comparison. It checks the outer archive before reading members, then the host, guest and exact checksum manifest without executing the package. Extraction requires a new destination in a trusted private parent. Neither a matching build nor a receipt establishes who authorized the source.

### Recheck a copied kit without launching it

After copying a preview to another machine, keep the original archive
and independently trusted pins. Use the same signature flags as before
if signed. For a digest-only evaluation:

```sh
python3 -IB scripts/rust-verify-kit.py "$kit" --archive-sha256 "$expected_sha256" \
  --host-sha256 "$host_sha256" --guest-sha256 "$guest_sha256" \
  --check-dir "$preview"
```

Expect `checked_directory: true` and `extracted: false`. This checks
both the archive and the existing files without executing, repairing or
replacing them. Use a private `0700` folder under a private `0700`
parent. Only `bay` (`0500`), `shell.tar` and `SHA256SUMS` (`0400`)
belong inside. Keep receipts outside. If anything differs, stop and
verify the source before extracting into a **new** directory with
`--out`. This is a point-in-time check, not permission to launch or
protection from later changes by the same account.

### Check an operator signature

For signed evaluation, require all three flags below **in addition to** the three independent pins. The trusted signer signs the exact tar file with OpenSSH `ssh-keygen -Y sign -n bay-preview-linux-x86_64-v1 -f KEY "$kit"` on a separate trusted system. The verifier never needs the private key. Obtain an OpenSSH allowed-signers file independently of the archive. Use a dedicated public key restricted to that namespace and the expected principal. Do not accept trust policy from the download.

```sh
python3 -I scripts/rust-verify-kit.py "$kit" --archive-sha256 "$expected_sha256" \
  --host-sha256 "$host_sha256" --guest-sha256 "$guest_sha256" \
  --signer release@example.invalid --allowed-signers "$trusted_policy" --signature "$kit.sig" \
  --out "$preview"
```

Check `verified_signer` in the result. `null` is a digest-only verification, not a signed release. Never retry without the signature flags after a refusal. Extraction requires an operator-owned `0700` parent without symlink components. Signature verification does not establish freshness, independent reproduction or approval for personal use.

### Rehearse an upgrade and rollback

**History compatibility.** Make and verify an independent backup
**before** first use, not after the first Stop. The successor at
`de3b194` recognizes history index versions 1–8. The historical
`7464a8d` reader recognizes only 1–4. An index version alone does
not establish compatibility with every archive, configuration or guest.

| What you save | Minimum history index version |
|---|---|
| Deployment provenance, including a new Beginning or automatic checkpoint | 5 |
| Whole-file storage, including Undo data | 6 |
| A manual checkpoint with sealed input references | 7 |
| A Reset Beginning with sealed input references | 8 |

These are minimums, not a downgrade procedure. Removing references or
resetting history does not make a newer registry safe for an older
controller. Use the [tested rollback boundary](../acceptance.md#local-successor--73996b78--independent-run-blocked).

For a **stopped Process Draft**, keep the prior verified executable and its registry intact. Do not run two releases against the same registry or point an older binary at a registry written by a newer version. From the old version, export a full encrypted backup and verify it. Keep the key separately. Record the selected conversation, tool recipe, private notes and retained checkpoint IDs for comparison.

1. Extract the new kit privately and check both digests above. Initialize a **separate** `BAY_HOME` with the new binary. Use `fork` with the pre-upgrade backup. Review the new identity, policy and offline shell. Check ignored files, the Git index, notes and `ancestry` before starting an agent. Reinstall only reviewed dependencies. No subscription, binding or exchange authority follows the fork.
2. If validation fails, stop the new Bay. Export and verify any newer work under **another filename** before reverting. If the new Bay cannot export, preserve its entire registry and matching kit offline. Do not overwrite either copy or apply conflicting changes blindly.
3. Return to the untouched previous installation, or use that version with a fresh registry and the **pre-upgrade** backup. Verify the restored state. Use the matching newer kit to import post-upgrade changes into an inert directory for manual comparison. This is recovery into a new identity, not an in-place downgrade. Keep both archives: exporting a fork does not include its ancestry.

The [rollback drill](../../scripts/rust-rollback.py) uses disposable registries, two approved binaries, a dirty Git tree and a synthetic grant. Run unprivileged in a delegated scope, using the **host executable** digests from trusted records, not archive digests:

```sh
systemd-run --user --scope -q -p Delegate=yes -p MemoryMax=10G \
  -p MemorySwapMax=0 -p TasksMax=2048 \
  python3 -IB scripts/rust_rehearsal.py rollback \
  --candidate "$preview/bay" --candidate-sha256 "$new_host_sha256" \
  --previous "$old/bay" --previous-sha256 "$old_host_sha256" \
  --receipt "$parent/rollback.json" || exit 1
```

The drill substitutes another valid backup made with the same key and project identity after preview. Both the old approval and the wrong archive pin must fail before a new review can succeed. Both versions verify inherited objects and extract a pinned tree distinct from Beginning and current work. `occupied_fork_name` means the second fork was refused because the name was taken, not that the approval was consumed.

`--receipt` writes a new private file after temporary registries are gone and both executable digests are checked again. Compare `prior`, `candidate` and `rollback` inventory digests; separately compare `later` with `inert`. The receipt has no file names, contents or keys. The drill deletes its synthetic backups. For a real upgrade, keep both backups; a receipt cannot restore anything.

For both recovery drills, accept a receipt or handoff only if the
**guarded command exits zero**. The launcher withholds the summary
until final checks pass. A late failure can leave a receipt, manifest
or key files. Preserve them privately for investigation, not reuse.

### Rehearse a handoff to a second operator

Use the [cold handoff drill](../../scripts/rust-cold-handoff.py) on two
trusted Linux hosts. This creates synthetic data only. Use separate
unprivileged accounts, Git, Python 3.11+ and independently verified
copies of the same Bay host binary. Use the same reviewed drill source
on each side, including `scripts/rust-rollback.py`, `scripts/rust_routes.py`,
`scripts/rust_rehearsal.py`, `scripts/rust_phase_cost.py` and
`tests/e2e/lab.py`. Don't run scripts from the transferred media.

**Source:** choose two new, absolute, private directories on separate
trusted storage. Keep key material out of the archive directory.

```sh
umask 077
mkdir -m 700 "$media" "$keys"
systemd-run --user --scope -q -p Delegate=yes -p MemoryMax=10G \
  -p MemorySwapMax=0 -p TasksMax=2048 \
  python3 -IB scripts/rust_rehearsal.py cold-handoff --bay "$preview/bay" prepare \
  --bay-sha256 "$host_pin" --media "$media" --keys "$keys" || exit 1
```

Record `manifest_sha256` over a separate trusted channel. Only a
successful run produces a usable handoff. The source registry is
temporary. Transfer `draft.bay` and `inventory.json` together, then
deliver `archive.key` and `session.key` separately from the archive.
Use private copies, not links. Preserve the two keys separately for
real backups; the drill uses one private key directory for convenience.

**Receiver:** take the source offline. Use new private local directories
owned by the receiver (0700, files 0600). Set `host_pin` from your
independently verified kit and `manifest_pin` from the source operator.

```sh
systemd-run --user --scope -q -p Delegate=yes -p MemoryMax=10G \
  -p MemorySwapMax=0 -p TasksMax=2048 \
  python3 -IB scripts/rust_rehearsal.py cold-handoff --bay "$preview/bay" receive \
  --bay-sha256 "$host_pin" --media "$media" --keys "$keys" \
  --manifest-sha256 "$manifest_pin" || exit 1
```

The receiver checks the dirty Git tree including its index, private
home, history, Beginning and a distinct pinned tree. The fork must be stopped, offline and
unbound without grants. A separate conversation key restores a synthetic
Pi journal under a fresh ID and its earlier note without replacing
current work. Neither operation starts Pi, calls a provider or proves
native continuation. Both operators retain their input copies. Record
the two hosts and accounts independently: success on one host is only
a rehearsal, not proof of an independent restore.

**Rehearse OMP recovery.** Add `--harness omp` to **both** commands
with new media and keys. This selects a synthetic OMP journal and a
referenced attachment. The source removes both working copies before
backup. The receiver checks the fresh journal ID, normalized transcript,
attachment digest and recovered note independently. Add `--compare-import`
on receive to compare the imported package with the saved point. In the
disposable receiver, the drill first repeats confirmation and preview
with both files present, then with just the recovered note or just
the journal. Each must reserve the reviewed ID without changing private
files or selection. The drill puts both files back before comparing.
Do not move journals or replay approvals in real Bays.
Omit `--harness` for the original Pi drill. A different adapter on the
receiver is a mismatch, not permission to translate the journal.

**Include staged tools in the rehearsal.** With a development binary
supporting `bay tool verify --id`, add `--with-tools` to **both**
commands. Use fresh media. Transfer `toolkit/` alongside `draft.bay`
and `inventory.json`, preserving private permissions. The toolkit is
**not encrypted**. It contains a recipe and a copy of `/usr/bin/true`
in the selected harness slot, not an agent, account or conversation.
The independently transmitted inventory pin covers both the recipe pin
and the source executable digest. The receiver verifies the complete
bundle before import, checks that the new fork has no staged tools,
reinstalls the exact bytes and rehashes the installation. It checks
that startup remains a stopped offline shell without grants. This does
not qualify executing a real agent on a different machine. Omit the
flag on both ends for the original archive-only drill.

### What does Process cost?

Use a quiet Linux host and the extracted preview. Review the candidate,
runner and tool hashes against independent copies before measuring.
`--sysroot` selects a trusted GNU/Linux x86-64 compiler to copy into a
disposable private home. Without it, batch mode can skip compilation.

```sh
cost() {
  systemd-run --user --scope --quiet -p Delegate=yes -p MemoryMax=10G \
    -p MemorySwapMax=0 -p TasksMax=2048 \
    python3 -IB scripts/rust-cost-evidence.py --bay "$preview/bay" "$@"
}
unset plan_id
sysroot=$(rustc --print sysroot) &&
  cost --case batch --sysroot "$sysroot" --samples 3 --review
```

Stop if review failed. Only after independently checking that report,
set `plan_id` to its `plan_id` and run separately:

```sh
cost --case batch --sysroot "$sysroot" --samples 3 --expect "${plan_id:?review first}"
```

Repeat exactly the reviewed options. Stop on any refusal, changed
input or missing report. Do not run the underlying measurement scripts
directly. These [supplemental costs](../acceptance.md#candidate-bound-supplemental-costs)
use three to five samples and a private scope; the limits are for
the lab, not a default per Bay.

**Historical comparison** (older runner, not the command above):
Linux 7.3.8 x86-64, Git 2.56.1, Rust 1.85.1, offline Draft and the
optimized preview. **Median / p95 milliseconds**, eleven measured
samples after one warmup, zero failed commands. With this few samples
p95 is the slowest observation.

| Operation | Native | Process Draft |
| --- | ---: | ---: |
| Launch `true` and exit, including Bay's stop checkpoint | 0.44 / 0.53 | 52.67 / 59.48 |
| Git status inside the workload | 8.11 / 8.52 | 8.07 / 8.85 |
| SHA-256 of 4 MiB | 3.95 / 4.45 | 4.00 / 4.21 |
| Incremental `rustc` metadata after a one-line edit | 16.90 / 17.53 | 16.54 / 17.62 |

The batch comparison includes launching and tearing down the barrier each time. The other rows run within one invocation per side, native first. Small differences may be noise. This is not interactive prompt latency, a large Cargo build, or a fleet test. The synthetic project used 4,411,392 allocated bytes, history 221,184 and the private home 416,976,896 **including the compiler copy**. These are filesystem blocks, not a disk reservation. The JSON includes child CPU time but not idle controller cost or aggregate cgroup usage.

## First open · Draft Mode — Copy Workspace

Start, Open, Shell and Watch carry the selected settings through to the supervisor. If another terminal adopts settings or migrates the workspace between selection and startup, review the refreshed workspace instead of retrying blindly. After upgrading Bay, stop an older supervisor with `bay stop UUID` before opening it again if it rejects the new request format. Bay checks the running supervisor’s capabilities first. Older supervisors cannot prove a lost Stop reply.

Use unprivileged x86-64 Linux, the pinned Rust toolchain, `/usr/bin/bwrap` 0.13.1, user namespaces, seccomp and a delegated cgroup v2 user session. Use a local filesystem and a short private path for Unix sockets. A refusal is not a request to launch the agent outside Bay.

```sh
cargo build --locked -p bay-cli
export PATH="$PWD/target/debug:$PATH"
lab=$(mktemp -d)
export BAY_HOME="$lab/state"
bay init
mkdir "$lab/example"
cd "$lab/example"
printf 'original\n' > hello
# Check ignored files and Git history too. No name warnings does not mean no secrets.
bay enroll demo --from . --quiesced --allow-exchange -n --inventory
# Inspect the paths and settings, then paste the Enrollment review value:
read -r review
bay enroll demo --from . --quiesced --allow-exchange --confirm "$review"
bay plan
bay
```

`--quiesced` means **you stopped other writers**. Enrollment copies the source, including ignored files and Git metadata. Remove sensitive inputs first. `--allow-exchange` opts into reviewed host changes; omit it for a private experiment. `--empty` starts without a copy. Keep the registry outside the source. The name can change; the UUID identifies the workspace. Use `--id demo` outside the binding or when ambiguous.

`--inventory` with `-n` lists every source path on stdout, including empty directories, hidden files and Git administration. Columns are kind, octal mode, logical bytes and escaped relative path. Only regular files count toward bytes; links do not duplicate their targets. No content or link targets are printed. Names and configuration can still be private. Keep any saved output outside the project. This is not secret detection.

First use and explicit enrollment also flag common private names such as `.env.local`, `.ssh`, `.npmrc` and `auth.json`, even inside nested or ignored directories. The summary shows at most eight paths and counts additional matches. These warnings neither exclude files nor certify that a project is safe. Cancel, remove private material and preview again before granting access. Deleting a file later does not remove it from the Beginning checkpoint.

Check **Registry** and **New working copy** before approval. The first reports available space, the second logical copy bytes (zero for Live or empty). Neither predicts actual allocation: reflinks may share blocks, and tools, history and metadata cost extra. Beginning lives in this registry, not on independent storage. A change in the low-space warning invalidates approval. Even `--yes` cannot bypass the checkpoint reserve. Free space locally and review again.

**Check what the agent can change.** Read `Writable` to distinguish the original from a private copy or empty project. A Draft needs separate host approval for Apply even when exchange is enabled. `/home/dev` is private to the Bay, not the host’s home; `/tmp` is temporary. Balanced starts without service grants. If you selected profiles, review each destination, mode and byte count on stderr. Seed files are initial copies; managed files are checked on cold start. Both are readable by the workload. Overlapping destinations block the preview. Beginning is verified before publication and covers the project, not arbitrary private home files. Use a full backup for the latter.

**Check what will run.** `Entry command` shows the configured argument list and working directory; `Policy sources` identifies built-ins, registry defaults, pinned profiles and the new workspace’s private `bay.toml`. A project file with that name does not control Bay. Look for `Inspect project input` warnings: tools may load nested hooks, MCP definitions and build settings. Bay shows known root names and up to eight nested hints. Absence of a warning is not clearance. Inspect the full inventory before copying unfamiliar code.

**Start in a subdirectory.** For example, review the entire monorepo but open its API shell:

```sh
bay enroll services --from . --quiesced --entry shell --cwd project:/apps/api -n
bay enroll services --from . --quiesced --entry shell --cwd project:/apps/api --confirm "$review"
```

`--cwd` needs an explicit `--entry`; changing either requires a fresh review.
The directory is relative to the project, not the host binding. **It is not an
access boundary.** Live edits, Draft copies and Beginning still cover the whole
project. The effective entry, even when inherited, needs an existing directory
without symlinks. Empty projects start at `project:/`; use `--entry shell` to
replace a nested default, then change settings after creating the directory.
A warm rejoin keeps the running terminal's own working directory.

Enrollment and migration also show up to eight additional automation
paths, such as `justfile`, `pyproject.toml` and editor workspaces. They
do not displace the hook warnings. Migration reports any excess in
`omitted_automation_inputs`. Names are hints, not script contents or
proof of safety. Regenerate enrollment and startup approvals after an
upgrade. Apply and Absorb also require exact review of agent instructions
in `AGENTS.md`, `AGENTS.override.md`, `CLAUDE.md`, `CLAUDE.local.md`,
`GEMINI.md`, `SKILL.md` and project `bay.toml`. These files do not
configure Bay. Review them before switching agents: another harness
may read instructions the previous one ignored. Enrollment and migration
also flag common agent directories such as `.agent`, `.claude` and `.codex`.

Before approving OMP or Pi, check the `Checkpoints` line for conversation, attachment and private-note inclusion. Each choice and the encryption requirement has its own `Policy sources` entry, even when no profile sets it.

The `Enrollment review:` value on stderr binds the proposed UUID, registry storage, source root and digest, resolved settings, their displayed origins and imported executable paths and digests. Repeat the same arguments, replacing `-n --inventory` with `--confirm VALUE`. Even moving an unchanged setting from built-ins to registry defaults can require another review. Regenerate earlier preview tokens. After a lost reply, check the UUID before the colon with `bay status --id UUID`; the approval cannot recreate a quarantined or purged registration. `--yes` skips review and does **not** bind an earlier preview.

After preparing Beginning and staging tools, Bay checks the registry owner and exact `defaults.toml` revision again before publishing, including with `--yes`. Adding or removing the file, or changing even a comment, can stop creation. Review the current defaults and preview again. This is a final check, not a lock on edits from other host programs.

Bay releases the registry and any Live folder lock before printing
the new UUID. If output stalls, another terminal can inspect the
registration. Don't repeat enrollment just because the receipt is late.
If Bay reports a published UUID but can no longer verify its directory,
check the original storage and mount first. A different folder under
the same name is not proof that registration succeeded. Don't enroll
another copy or backfill a replacement.

**How long will a manual save last?** Check History in the enrollment
review. New saves can displace manual ones, even if named. The protected
point and pins do not consume rolling slots. If Open saves are enabled,
reattaching can also use a slot. Unlimited count does not reserve storage.

**Who approves a folder default?** Review `opening.signatures` in the
preview. Each still-bound previous or proposed selection with a Settings
key signs the same plan separately, in UUID order. This includes a sole
binding that would become the implicit choice on clearing. An unrelated
sibling or a workspace no longer bound here does not sign. Confirming
a default never signs a launch. If bindings or signers change during
approval, preview again. Signed selections also require the affected
signers' workspaces to be available at publication. Finish a pending
transfer or settings update first. After a lost receipt use
`bay default --show`.

A default review belongs to one folder and one change. Setting and then
clearing the same default does not revive a previous confirmation.
Replacing the directory also invalidates a pending Clear. After an
interruption, check the current choice, then preview again if needed.
Older default previews require a new `-n`; existing choices still work.

In `bay -i`, press **d** or search `:folder choice` to see what bare
`bay` would open **in the directory where you started the dashboard**.
In `--plain`, enter `folder`. This reads the current bindings even when
your filter hides every row. It doesn't move the selection, start a Bay
or print host paths. The highlighted row may differ from the folder
default. Press **p** to inspect the highlighted Bay instead.

**Which Bay would open here?** `bay default --show` reports folder
selection without starting a runtime or asking to create a Bay. `folder`
and `bindings` show the nearest native shortcuts, including their approved
barriers, entry kinds and modes. `selected` is a UUID for `nearest` or
`default`, a legacy VM ID for `legacy`, or null if there is no choice.
This is not a readiness check.

`dormant_default` describes a saved preference here when no shortcut is
bound directly to this directory. It doesn't affect today's selection,
which may come from a parent. `matching` means returning a Bay from trash
can activate the preference again. `changed_folder` means the preference
no longer matches this folder or registry and would block that opening.
Review `bay default --clear -n` **in this directory** to remove only
that preference. `none` means no dormant preference. For `unavailable`,
inspect private storage before remapping.

- `unbound`: bare `bay` offers setup. `ambiguous`: choose a UUID.
- `changed_folder` or `unbound_default`: the saved choice no longer
  matches the directory or a bound Draft. Review it in `folder`.
  New choices check directory creation time where available. Old choices
  retain the device and inode check until renewed.
- `legacy_overlap` or `legacy_ambiguous`: select explicitly. Retired
  legacy VMs do not block new defaults.

**Multiple Drafts in one folder.** Run `bay default --id demo -n` in the exact bound directory. Review the UUID and other bindings, then `bay default --id demo --confirm "$plan_id"`. Bare `bay` and `bay open` now select that Draft by UUID, even after a rename. An explicit selection wins, and a deeper binding wins in a subdirectory. Replacing the bound directory requires a fresh review. Use `bay default --clear -n` and confirm separately to remove the preference. This host-only choice never resolves an ambiguous Stop, checkpoint, Apply, Trial or other operation. Supply `--id` for those.

**Rename a stopped workspace:** `bay rename new-name --id UUID` keeps its identity and history. An unchanged name does not rotate the generation. After an interruption, use `bay migrate receipts --id UUID` to settle the local journal and inspect the result. Before the new lock became durable, Bay keeps the old name; after it, Bay completes the new preferences and records the rename. Do not edit preferences during recovery. After a name change, withdraw the old routes and approve only the ones you still need.

For a separate preview, run `bay rename new-name --id UUID -n`, then
repeat with `--confirm PLAN_ID` instead of `-n`. A settings gate requires
a `rename` signature for a changed name, including from the console.
Verify both names, UUID and review ID. A competing rename or edit while
signing invalidates the review; rerun the preview.

**Upgrading manual broker settings:** Stop old runs first. New managed runs and Trials withhold unbound version-1 `broker.json` routes even on Balanced. Review `bay policy list --id UUID` on the host. Record the destinations you still want, then `bay policy revoke --all --id UUID` removes all saved routes for that workspace. Recreate selected grants using `bay policy` below. Copying an old file back does not authorize it.

**Name a new Bay.** Bare `bay` and **n** in `bay -i` suggest a name from the folder, not from repository settings. For example, `DefraDB.rs` suggests `defradb.rs`, then `defradb.rs-2` if taken. Press **Enter** to accept it, type to replace it, or move the cursor to edit. **Esc** cancels. Naming does not approve copying or opening. A concurrent registration can still take the name before approval; Bay refuses rather than silently picking another name.

If you type `Test`, **Tab** accepts the displayed `test` correction. Bay does not silently change your name. In the library, **!** expands a long notice, including receipt IDs that do not fit on the screen.

Wait for **Confirm** before typing `y` in the library. Bay cancels if the answer is already queued when the final page appears. If Stop will disconnect other clients, wait for the disconnect warning, press `d`, then wait for the separate Stop confirmation. Acknowledging the warning alone does not stop anything.

**Review from the terminal.** Press **f** during guided review or type `files` at a plain `create` prompt to inspect all paths. Bay checks the listing against the initial review and asks again. A changed tree cancels the request. For a large project, redirect `-n --inventory` to a private file outside the project instead.

Before typing `create`, check the source path, tree fingerprint, effective settings and any executable paths and SHA-256 digests. The tree fingerprint covers contents, paths, links, permissions and modification times. Bay compares the saved Beginning with that review and refuses a changed source, replaced executable, changed effective settings or replaced workspace store. Review again rather than bypassing a refusal. `-n` previews only; a later `--yes` approves the inputs at that later invocation. Neither a digest nor a checkpoint filters secrets.

Safe internal symbolic links can remain in the seed. Bay compares the link targets as text without following them. Apply and Absorb transfer regular files only: select the exact file with `--path`, not a link or a path through one. Selecting a link refuses the review.

**Check for unpublished work.** Use `bay status --git` for this workspace or `bay list --git` for all. `bay plan --git` and `bay status --git --json` include the same `git` label as `bay -i`. These are local observations, not a fetch. Ahead/behind counts compare the locally recorded upstream, not the current GitHub server. `unknown` is not clean. Stop a guest that holds the latest files before inspecting them. Omit `--git` to skip the probe.

The selected row in `bay -i` and `bay status --git` show **Git observed**. JSON includes `git_observed_at` (RFC 3339, or `null` when unavailable). This is the time Bay checked the working tree, **not** the time a remote was last contacted. A cached `last:` label keeps the original observation time. Press `R` for another local check. `clean` describes files only: a clean branch can still be ahead or diverged.

Bay counts changes to Git's executable bit even if the repository has
`core.fileMode=false`, for example after a move from another filesystem.
A script that only gained or lost execution permission can therefore
appear dirty in Bay while ordinary `git status` looks clean. Compare
with `git -c core.fileMode=true status`.

Bay also checks exact filename spelling without Git's untracked cache.
For example, after copying to Linux, `hello` and `HELLO` can be separate
files even with `core.ignoreCase=true`. An unstaged case-only rename may
count as a deletion and a new file. Case-sensitive ignore rules can also
show more changes. Compare with `git -c core.fileMode=true -c core.ignoreCase=false -c core.untrackedCache=false status -uall`.
Bay checks Linux symlinks as links even with `core.symlinks=false`.
Replacing a link with a file containing its target text is a type change.
The probe also uses Git's full stat checks and change time, so an
equal-size replacement with the old modification time is not skipped
merely because a copied checkout requested minimal checks. This remains
a Git observation, not a full content or integrity verification.
The probe does not edit Git settings or change which files Git WIP saves.

Local `git replace` rules can change the ancestry shown by ordinary Git.
Bay ignores those substitutions when checking unpublished work, just as
it does for Git WIP. Compare with `git --no-replace-objects rev-list
--left-right --count 'HEAD...@{upstream}'`. The first count is ahead,
the second behind. This does not remove replacement refs or fetch updates.

A partial inspection is not a clean result. Bay reports `unknown` for submodules, tracked paths marked `assume-unchanged` or `skip-worktree` (including sparse checkouts), and warnings during `git status`, such as an unreadable subtree. Inspect those cases separately. Bay never clears index flags or changes permissions to obtain a result.

**Why does a clean diff still need review?** A merge can be waiting for
a commit even when its result matches the original tree. Bay withholds
the counters while it sees markers for a merge, rebase, `git am`,
cherry-pick, revert, bisect or pending sequencer steps. Run `git status`
inside the Bay to inspect the operation. Bay never finishes or cancels
it for you. Refresh after resolving it.

If Git selects a different working directory (for example, a copied
`core.worktree` setting), Bay withholds the counters even if that other
checkout is clean. Check `git rev-parse --show-toplevel` inside the Bay
before relying on Git status. Bay does not rewrite the repository config.

Bay also withholds a fresh Git reading when it cannot establish workspace
custody, during a pending transfer, or when it detects a checkout replacement
or supervisor change during the probe. Finish recovery and refresh. Checking
Git does not settle a pending operation. A running editor can still change
individual files during a scan; this is not a snapshot.

For scripts, `bay list --git --json`, `bay status --git --json` and
`bay plan --git` include `git_report` on native (version 2) rows. It is
`null` when unavailable and omitted without `--git`. Check `kind` first:
`none` means not a repository. For `git` and `github`, `dirty` counts
changed entries. Interpret `ahead` and `behind` only with `tracking` set
to `tracked`. A zero for an untracked branch proves nothing about pushes.
The report contains neither branch names nor commit IDs.

In `bay -i --plain`, type `git review` to check just the rows matching
your search and filters. It leaves the selection alone. Results include
uncertain or unchecked rows. Use `r` to refresh membership and repeat
`git review` for fresh local readings; `git` checks only the selected row.

Use **`bay list --git-review`** to find work that needs a closer look.
It runs the same local checks as `--git`, omitting only confirmed
non-repositories and clean tracked branches even with their local upstream.
It keeps dirty, ahead, behind, diverged, unborn, detached and no-upstream
rows. Unknown results, guest custody and legacy rows stay visible even if
a cached label says clean. An empty list says nothing about remote changes
since the last fetch. `--json` keeps the normal row format.

In **`bay -i`**, press **D** (Next Git review) to jump through the
current search and filters, wrapping at the end. This uses each row's
last local observation, including rows marked `last:`. It includes
unchecked, unavailable and legacy rows. A previous clean result can
miss subsequent edits: press **R** to recheck the library. As checks
finish, the selection stays put until you navigate again. **D** never
opens a terminal or fetches from a remote.
If registry storage or membership changes, the next inventory drops
cached Git labels. A pending sample that fails this check triggers an
inventory refresh. Bay compares actual directory entries at each
inventory refresh, even when timestamps coincide. Between refreshes
it monitors membership changes for pending Git samples, repeating
the entry comparison if watches are unavailable. This does not watch
file edits inside a project. Select an unchecked row to check just that project
or press **R** for a full sweep.

For a custom report restricted to native workspaces:

```sh
bay list --git --json | jq -r '.[] | select(.version == 2) |
  select(.git_report == null or (.git_report | .kind != "none" and
    (.dirty > 0 or .tracking != "tracked" or .ahead > 0 or .behind > 0))) |
  [.name, .git] | @tsv'
```

In the new terminal, write `echo edited > hello`. Press **Ctrl-]**. The shell stays alive. From the host, use `bay` again to reattach, or `bay -i` to browse. Git observations don't fetch and can't establish that a remote tracking ref is fresh.

Reattaching to a Process terminal redraws the supervisor's current visible cells, not an arbitrary suffix of terminal output. The process owns unsent input. This isn't a transcript, scrollback archive or terminal-memory checkpoint: Stop ends the process. Workspace labels in supported terminal titles distinguish a **Draft** from **LIVE**. The title is a convenience, not a trusted identity check; review the host UUID and target before a write.

`bay watch NAME` marks supported tab titles **Watching · input disabled**
before the workspace name. It does not send typing or resize the writer.
Watch skips application terminal strings such as OSC clipboard updates,
links and title changes. Link text remains visible. This is still live
terminal output with screen controls, not plain text or a safe log viewer.
A multiplexer may hide the title. **Ctrl-]** leaves Watch, even when the
writer's detach policy would stop the Bay.
After an application sends a full terminal reset (`ESC c`), Bay sends
the workspace title again, including the input-disabled label for Watch.
The activity marker returns to neutral until the next title update.

For Rust workspaces, `bay list --json` is registry-only: `phase_observed: false` with `phase: "unknown"` means **not checked**. `bay list --runtime --json` requests runtime checks without Git. `--git` requests both. If a probe returns `unknown` with `phase_observed: true`, don't assume the workspace is stopped. Recheck with `bay status --id NAME --json`. A second Stop doesn't create a second checkpoint.

For `list`, `plan` and `status`, read the complete response and check
the exit code before updating a launcher. A failed write can leave a
partial list or label. Discard it and request a new observation rather
than treating missing rows as stopped or removed.

A change to the owner or project, workspace or registration directories
during a library scan can invalidate the result. Retry `bay list` or
refresh with **R** in the console. Bay does not hold the registry lock
while checking Git. Rows are observations at different times, not a
simultaneous snapshot of every running process.


Alternatively, with an initialized registry, run bare `bay` in an unbound folder. Stop outside writers. Name the Bay, highlight a workspace mode with the arrows and press **Enter** to review. The default is a private Draft. Read the entry command, permissions, recovery settings and file warnings. Press **f** for the inventory, **v** for settings and policy sources, **Esc** to return from either. **Space** advances one page. Only **Y** on the last review page creates and opens the Bay. If two terminals review the same unbound folder, only one first-use approval can succeed. Reopen after a binding change. If the workspace store is missing, check the mount and registry instead of initializing over missing data. Explicit `enroll` can intentionally create additional bindings; choose among them with `--id`.

**Customize first use.** Press **Tab** instead of Enter on a valid name
or the highlighted workspace mode. In a line prompt enter `:options`
instead of the name, then give the name. Enter on the normal path still
takes you straight to review. In **Options**, choose with arrows and Enter
(or type a number in plain text). Esc or a blank line cancels setup.

- **Barrier:** inherit the host configuration or select Process, Container
  or gVisor. The latter two require a previously imported local OCI image.
  Compare the **full digest**, not the short label. Bay verifies the selected
  image before approval and checks it again before creation. A VM requires
  a separate migration review.
- **Network:** Process Drafts can select Off, Restricted or Balanced. This
  does not grant a route. Explicit OCI choices are offline. Customizing
  Live fixes the barrier to Process and the network to Off. Inherited
  settings must form a supported combination or enrollment fails.
- **Entry:** inherit your configured command, start the approved shell, or choose None
  to start without attaching. Use explicit `bay enroll` for custom arguments
  or importing an agent executable. Inherit leaves the local field unset;
  review the effective command and its source before approving.

**Plain text:** `BAY_PLAIN=1 bay` uses line prompts, as do dumb or very small terminals. Type `.` for the suggested name, `copy` for the private Draft, `files` to inspect paths and `create` to approve. Blank cancels. `NO_COLOR=1` keeps keyboard navigation without color. For scripts use `bay enroll` with explicit flags, not piped answers.

**Read-only library:** `bay -i --plain` (automatic for `TERM=dumb`) prints a snapshot and waits for a line. Add `--id ID` to select a particular Bay. Type `/text` to filter by name, ID, entry type, preset name or tag. Cycle `f` (state), `m` (mode) and `v` (barrier) to narrow the results. `/` clears **all** filters. Use `list` to repeat the snapshot and `r` to refresh without following a replacement name. `>` marks the selection. Inspect it with `plan`, `settings`, `routes`, `resources`, `storage` or `git`.

**Tag a workspace.** Put this at the top of its host-owned `bay.toml`,
before any `[section]`, not in defaults, a profile or the checkout:

```toml
tags = ["Backend", "release-2", "team.db"]
```

Use up to 16 distinct tags (case-insensitive), each 1–32 ASCII letters,
digits, dots, underscores or hyphens, beginning with a letter or digit.
Don't put secrets in labels. Review and adopt with `bay config refresh`
while stopped. As with any settings adoption, check grant changes first.
Press **R** or use plain `r` to refresh. Search `/backend` for
`Tag: [Backend]`. Inspect **i** or `settings` to compare pending tags.
Only approved names are searchable; commands, arguments, paths and
unapproved changes aren't indexed. A preset match doesn't select or run it.

Use `history` for saved checkpoint IDs, events, coverage, labels and protection. Add one filter, for example `history protected`, `history beginning`, `history manual`, `history automatic` or `history pinned`. `history sessions` lists encrypted conversations; `history issues` lists failed conversation captures. These views inspect the index, not message contents or recovery integrity. No background refresh, cursor movement, launch or restore commands. Use `q` or Ctrl-D to leave. For scripts, use `bay list --json --git` instead. Nonempty `NO_COLOR` keeps the full-screen interface but disables styling.

**Find one Bay by ID.** In either console, type `/` followed by the full workspace UUID **with its hyphens** and press Enter. A complete UUID matches only the displayed ID, even if another workspace has it in its name. A missing ID has no match. Shorter non-UUID fragments search all fields; check the selected ID before acting.

**Short panes:** At 60 columns by 12 rows or larger, use **N** to rename a stopped Bay or **l** to label a new checkpoint. Enter opens review, not approval. Check the workspace UUID on every page; use Page Down to reach the confirmation. Escape, resizing or losing focus cancels text entry. Below that size the library stays read-only.

History also supports scoped Save, Restore, conversation recovery and Undo at 60×12. Hover or use **j/k** to read each option before previewing. Press Space through every comparison page. A wrapped review ID continues on the next line. Check the source or destination on every page: **LIVE** recovery can replace host files. Only uppercase **Y** on the final page confirms.

**Draft exchange in short panes:** **a** reviews Apply to the original, **b** reviews Absorb into the Draft and **e** shows exchange receipts. Use **d** to inspect a local diff only if it is safe to show the contents, and **i** to review hashes. Page Down through the full review. Confirm only on the last page with **A** for host writes, **B** for Draft writes or **U** for Undo. Wrapped receipt IDs continue directly below the first half.

With **Everything** (`restore --include-session`), if the project already matches, Bay imports a new conversation but does not replace files or create a new Undo receipt. `files_restored` reports actual replacement, not whether you requested it. The current conversation selection stays unchanged.

When `files_restored` is true, use `undo_preview` to review reversing
the file change identified by `receipt`. **Undo changes only files**:
it leaves the imported journal in place. Reopen the replaced folder in
Live Mode first. In History press **Enter** for the full notice. If
stdout fails after import, stderr reports the committed result; do not
import again to recover the ID.
If the file step or receipt check fails after import, History shows the
imported ID before returning to the library. Check the project and
`bay checkpoint receipts --id UUID` before deciding how to recover.

New registrations keep a UUID marker in `$BAY_HOME/registrations` separate from the workspace. If a marked directory disappears, Bay refuses automatic selection, listing and reinitialization rather than silently selecting an ancestor or starting fresh. Check the storage mount and restore the missing directory. If another workspace has a damaged configuration, use the intact workspace’s full lowercase UUID, for example `bay emergency-stop --id UUID` or `bay checkpoint list --id UUID`. Name lookup still needs readable sibling configurations. A missing registered UUID never selects a legacy VM. Keep the whole registry together: markers are not backups and cannot detect loss of both copies or directories that predate registration tracking.

Enrollment, single-workspace Fork and settings Kit Restore approvals
cover the registry, workspace storage and registration
directory identities, including creation time where available. After a
storage switch, run a fresh preview. Adding a sibling to existing storage
does not by itself invalidate a review. Creating the first registration
directory in a legacy registry does.

If a terminal still points at a removed directory after a tree swap,
use `bay plan --id NAME` or `bay checkpoint list --id UUID` with an
absolute `BAY_HOME`. Explicit workspace selection does not need the
old directory. Change to a valid directory before relying on a relative
path or automatic folder selection. Bay will not guess a new binding.

For a registry created before tracking, stop any unmarked workspaces and run `bay registry backfill -n`. Compare the listed UUIDs, names and generations with your independent inventory. `bay registry backfill --confirm PLAN_ID` adds missing markers for intact workspaces only. Discovery never backfills them. A marker cannot identify a workspace that was already missing at the time of review.

If the workspace list changes while Bay resolves a folder or name,
retry the selection. Folder lookup also checks registration changes
so a missing nested Bay cannot silently redirect you to its parent.
Use the exact UUID for recovery without reading sibling configurations.

A broken link at `workspaces/` is not an empty registry. Check storage
before continuing. If a controller endpoint remains after interruption,
finish controller recovery before previewing or confirming registration.
Bay releases the registry and workspace locks before printing the review
or receipt. Recheck the preview if another operator has made changes.

Finish pending transfers and checkpoint recovery first. Replacing the
registry, workspace store or registration directory invalidates the review
even if the missing UUIDs are unchanged. So does moving an unmarked
workspace to replacement storage, changing its approved settings or
making a new checkpoint. Backfill records identities, not
working files. After interruption some markers may already exist. Check
storage, run `bay registry backfill -n` again and review the remaining IDs.
An empty `missing` list needs no confirmation.

Enrollment flags known project inputs such as `.envrc`, `.mcp.json`, Git hooks and a repository `bay.toml`. These are project files, not host policy. Review them before starting tools that load them. The list is not exhaustive.

`bay -i` shows the workspace list while Git checks run one at a time. Press **?** for keys. Use **/** to search by name, ID or entry type, **Enter** to keep the filter, then **Enter** again to review opening the selected workspace. **Esc** during typing restores the previous filter and selection if still available. Outside search it clears the filter. **Home/End** jump to the first/last match. The selected workspace shows retained and expired Trial counts when present. Press **R** to refresh after outside edits or Trial cleanup. The console keeps your filter and selected workspace when possible across refreshes and actions, discards stale observations and refuses confirmation if the workspace configuration generation changed. No dashboard database or background service is needed.

Combine **f** (run state), **m** (Draft or Live) and **v** (barrier) with search. Press again to cycle each filter back to all. **Attention** includes unknown, failed or maintenance states and pending or unavailable settings. VM custody alone does not establish a running agent. Legacy VMs have no Draft/Live mode. **Esc** cancels an unfinished search; outside search it clears all filters. A refresh never selects a replacement for a row that stopped matching.

Start on a particular row with `bay -i --id ID` or a unique name. An unknown or ambiguous selection fails. Otherwise the console selects the nearest unique folder binding or, outside a binding, the first name alphabetically. Rows sort by name ignoring ASCII case, with stable identity as the tie-breaker. Renaming a Bay moves its row, not your selection. Tied bindings require an explicit selection even when a default exists for bare `bay`. Below 60 columns or 12 rows the list is read-only. Resizing or losing focus cancels a pending list confirmation.

Search results group name matches first, then IDs, entry types, preset names and tags, keeping alphabetical order inside each group. A Bay appears once. If you search `/shell`, `Name: [shell]` distinguishes a project called `my-shell` from an `Entry: [shell]` match. Look in the title for the selected match when space allows, or next to each result in `--plain`. A still-matching selection stays put even if another result sorts above it. Press **Home** to select the first result.

**Compare projects without opening them.** On a Rust row, use **Tab** / **Shift-Tab** or **]** / **[** to cycle Overview, Entry and Checkpoints. Move with **j/k** to compare the same detail across Bays. Entry lists approved preset names and tags, not arguments or proposed edits. Checkpoints shows the rolling count and effective Stop, Open, handoff and timer settings. It doesn't count retained points or verify a backup. Use **p** for the full policy, **h** for actual saves and **i** to review pending preferences. Compact and legacy rows keep the overview.

If an individual `bay.lock` is unreadable, the console shows **Unavailable** and its workspace UUID, without inspecting Git or guessing the barrier. No automatic selection or startup by name: choose a healthy row explicitly or use its full UUID. Restore the damaged lock from trusted storage, press **R**, then reselect. A missing registered directory or invalid registry still blocks the entire inventory. `bay list` never reports a partial inventory as complete.

Press **p** on a Rust workspace to preview the next open. Check which files edits affect, the approved network and entry type, pending preferences, checkpoint policy and shutdown settings. **Pending** does not mean adopted. Inspect whether the primary terminal has a controller, viewer and extra shell counts, and the latest and protected checkpoint IDs. The preview reads the index without waiting for a capture. It does not verify objects or repair interrupted saves; use History for verification. It hides command arguments and terminal contents, does not start or attach anything, and cannot approve the next open. Use the arrows or Page Up/Down to scroll, **Esc** to return. For a legacy VM use `bay plan ID`.

For a stopped, host-managed OMP or Pi entry, **p** checks the conversation the next cold launch would select. **Resume** shows the native conversation UUID, not the Bay ID. This can differ from the last committed `bay entry status` after an in-app switch. **Awaiting first turn** is an OMP reservation, not saved messages. **Missing history** does not switch to the newest file. Preview checks metadata, the selected header and the final newline, not attachments or message contents. It never commits a switch. For stopped microVMs, **Returned by guest** identifies the last recorded selection, not a resume prediction.

**Review who will be disconnected.** For a running Process, Container or gVisor Bay, **S** (Stop) and **C** (Checkpoint & Stop) show primary control, viewers, extra shells and pending handoff. When clients are connected, press **d** to acknowledge disconnection, then **y** to confirm. Successful Stop ends detached shells too. A changed writer, viewer, shell attachment or pending request invalidates the review. Reopen it before stopping. This review belongs to the console, not the noninteractive `bay stop ID` or emergency shutdown. Before pausing work, ordinary Stop cancels pending handoffs and sends a best-effort notice to connected terminals. If capture fails, request control again.

**Supported journal format.** A managed cold launch requires a version 3 session header. Pi expects it first. OMP can have a version 1 title record before it. Bay refuses unsupported versions rather than letting the harness rewrite them. Preserve the original; don't change just the version number. Matching the header is necessary but not sufficient for a session-inclusive checkpoint, which also checks the records and attachments.

**Unfinished journal** means the selected file doesn't end at a record boundary. Bay refuses a managed cold launch rather than appending to the partial record. It doesn't truncate the file, switch to another conversation or repair invalid JSON. The newline check alone cannot prove all earlier records are intact. Output printed by the harness is not proof that it saved the turn.

**Check from the command line.** `bay status --conversation` explains what
the next cold launch would select. `bay plan --conversation` adds the same
`conversation` metadata as `bay entry status`, including `last_selection`
and `will_resume`. This is opt-in, not part of compact status or a routine
Git check. It reads selection and journal metadata, never sends a request
or commits a switch. Use a private terminal: IDs can be sensitive.

For a running or detached host-managed Bay, **p** and `--conversation`
can show **Last launched or selected** for the configured adapter.
`state: warm` reports only Bay's committed `last_selection`.
`will_resume: null` means unknown: the terminal might be a shell, or
`/new` may have switched journals. Bay doesn't read the live pointer or
transcript. After Stop, check again before assuming which ID will resume.

Even when the default is a shell or command, **p** and the plain console's
`plan` check whether Bay can preserve a previous OMP or Pi switch before
starting the terminal. **Entry records unavailable** means to check the
private records and permissions, not reset the command. This check does
not expose the old selection. Ordinary CLI `plan` and `status` skip it.

Cold predictions also check native launch directories and whether a
previous switch in the other harness can be preserved. `previous_harness`
means that switch could not be verified. Check the other harness before
resetting anything. A blocked launch need not prevent saving an intact
selected journal. A successful prediction is not a tool or network test.

For stopped host-managed OMP or Pi, `unverified` gives a reason and
guidance, not permission to choose another journal. `not_checked` means
no reliable observation, for example during Restore or without a recorded
selection on a running Bay. Neither means a new conversation.
For a stopped microVM with native OMP or Pi, `--conversation` reports
`returned_selection` instead of a host resume prediction. While guest
custody or recovery is pending it reports `not_checked`. Non-agent
entries reject this option.

If the history index is busy, unreadable or awaiting collection,
`inspect_history_before_open` withholds the conversation or one-shot
prediction. Retry inspection after any writer finishes. A pending cleanup
is not evidence that a save was lost. Preview does not repair it.

**Check before saving.** On a stopped, host-managed OMP or Pi Bay, run `bay entry verify --id demo` to validate the conversation the next cold launch would select. Unlike `entry status`, this reads the conversation records and checks their parent links and supported attachments under your approved checkpoint preferences. It reports the conversation ID, format versions, counts and lengths, not message text. No conversation selected, capture disabled, malformed records or a package over 16 MiB? Verification refuses; the original stays in place.

`"saved": false` is deliberate. This does not scan the project, test an encryption key, save a checkpoint or promise the harness will resume. To check an **existing encrypted save**, use `bay checkpoint verify POINT --include-session` instead.

**Where will edits land?** Press **p** in `bay -i` or use `plan` in the
plain console. Live writes the original immediately. A Draft with host
exchange keeps changes private until a reviewed Apply. **Host exchange
disabled** means Apply and Absorb are unavailable, even if the Draft
was seeded from a folder. Separate terminals still share its edits.

**Verify the conversation you just reviewed.** Next open shows the
command with `--expect-id` when a selection is known. In a private host
terminal, use `bay entry verify --id demo --expect-id "$conversation_id"`.
`--id` selects the Bay; `--expect-id` requires the exact lowercase
conversation UUID. A changed or cleared selection fails without printing
a replacement ID. Unlike `entry inspect`, this never chooses an arbitrary
journal. It checks identity, not unchanged contents: a new turn in the
same conversation is included in the current verification.

**After microVM Stop**, `bay entry status` reports `returned_selection`
for native OMP and Pi. `recorded` identifies the conversation returned by
the guest, even if the journal is now missing. `none` means no saved
selection was reported. `unverified` means the guest record could not be
trusted for this entry. Run `bay entry verify` to check the actual package
before saving. Neither command predicts what the next guest boot will
launch or selects an older host conversation. Both require guest custody
to have ended.

In `bay -i`, press **p** to see the returned guest ID. With conversation
capture enabled, press **J** to check that exact journal. If another
terminal changes the selection, close and reopen the preview. The check
does not start the guest, import a session or promise a future resume.

**Did the last answer finish?** A saved reply can be a partial stream. In `bay -i` press **p** for Next open. For a stopped host-managed OMP or Pi Bay with conversation capture enabled, **J** checks the displayed resume journal, like `bay entry verify`. If the selected conversation changed, reopen the preview. Escape returns to a refreshed plan. No save or launch occurs. To check an encrypted checkpoint instead, use **h** → **J** or `bay checkpoint browse POINT --conversation`. Neither preview reads messages for this purpose until you request the check.

`error` or `aborted` can follow visible text. `length` means a limit; `toolUse` is a tool handoff. `stop` means the journal recorded a normal end, **not** proof of a successful task or a file edit. Check the diff separately before retrying. Bay follows parent links from the last record rather than borrowing another branch's answer. A new unanswered user message, an unsupported stop reason or no identifiable answer returns `null`. Auxiliary usage is not an answer. The workspace can write its own journal; this report never authorizes a retry.

**Check an import without selecting it.** `bay entry inspect CONVERSATION_UUID --id BAY_UUID` checks one named journal in a stopped Bay, including a stopped guest whose home has returned to the host. It uses the approved OMP or Pi adapter, working directory and attachment policy. Conversation capture must be enabled. It reports sizes, versions and the recorded stop reason, not message text. It reads neither the current private note nor a recovered note. No selection, checkpoint or launch occurs. This validates the journal, not its equality to a saved package. In History, press **J** on an occupied-ID warning when offered to run this same inspection.

**Does an occupied import still match the save?** On a stopped Bay run
`bay checkpoint browse POINT --conversation --compare-import IMPORT_UUID --id BAY_UUID`
(or `bay ancestry browse` for an inherited save). Use the **new** conversation
UUID from the Restore review, not the original. A successful `matching_import`
checks the exact journal except for its rewritten header ID, referenced blobs,
change history and any saved note in `recovered-notes`, never the live note.
Full conversation and attachment checks must be enabled, and note access if
one was saved. Missing data, later edits or a reused source ID refuse the
match. Preserve both copies. Equality does not prove who wrote the files,
whether a project restore succeeded or which session will open.

A leftover recovered note reserves its conversation UUID even when the
save contains no note. Bay checks the path without reading its contents.
It refuses the import rather than associating an unrelated note with a
new conversation. An unexpected note also prevents a match after import.
Preserve the existing data and use a fresh fork for separate recovery.

In History, choose **J** on the occupied-ID warning, then **M** on the
existing journal to compare against the selected save. This second step
also checks the recovered note if one was saved. **Match not established**
can mean a busy Bay or unavailable key, not necessarily changed bytes.
Escape leaves the import refused even when the comparison succeeds.

Neither `entry status` nor `entry verify` finishes an interrupted Restore for you. If recovery is pending, preserve both trees before requesting recovery. Don't delete a restore stage to unblock inspection.

While ownership transfer or controller cleanup is pending, Bay also
withholds cold entry records. `entry status`, `verify`, `inspect`, `reset`
and `select` won't clean up a socket or change a selection to proceed.
Check `bay status --id UUID` first. `entry list` without flags still
describes the approved presets, not whether they can start.

Keep the damaged file. To recover from an earlier session-inclusive checkpoint, run `bay restore POINT --session-only --key KEY -n`, review the inventory, then repeat with `--confirm PLAN_ID` instead of `-n`. This imports a new conversation without rewinding your project. Run `bay entry select NEW_UUID` to use it, or explicitly select another complete conversation. A project-only checkpoint has no conversation to import.

**Before relying on a conversation checkpoint**, pin it in History or review `bay checkpoint pin POINT -n` and confirm with `bay checkpoint pin POINT --confirm PLAN_ID`. Normal Stop points, including those from batch commands, can otherwise push the only conversation checkpoint out of rolling retention. Newer project-only points do not replace that conversation. Keep a separate verified backup and its key outside the Bay.

Press **h** on a Rust workspace to browse its saved checkpoints. **j/k** or the arrows select a point. Page Up/Down move through longer histories. **Protected** and **Pinned** are independent. **R** reloads the timeline and keeps the selected point if it still exists. On a stopped workspace or a running or detached host terminal, **v** verifies the selected manifest and stored contents, including the host side of a paired point. This does not compare current files, decrypt a conversation or restore anything. **Esc** or **q** returns to the same filtered workspace list.

**v** checks only the displayed revision. It can run alongside another settled check and never repairs interrupted storage. If the workspace or history is busy, wait for the writer before retrying. After Reset or expiry, press **R** and review the new selection. To check every point and undo receipt, use `bay checkpoint verify --all`.

When another terminal has control, **What would you like to do?**
shows the primary launch ID prefix, current entry, writer and viewer
counts. Use `bay terminals` for the full launch ID. Hover to read a
description, click to focus or navigate by keyboard. A first Enter
while hovering another row restores the focused description. A changed
writer, viewer, shell or pending request invalidates the review, even
if one viewer replaced another. Reopen the menu before deciding.

At 40 columns by 12 rows even a fifth choice (a detached shell) fits.
Page Down through the explanation and workspace warning before selecting.
Page Up goes back. Long names continue in the explanation. Resizing
returns focus to Cancel. Escape always closes the menu.

**After an upgrade**, use the same Bay version for every client of a
running workspace. The new occupied menu and the previous menu cannot
review one another's sessions. Both directions refuse without taking
control. Keep the original writer running. Use its matching executable
to check `bay terminals` and finish the work; switch versions after a
planned Stop. Never restart to clear a menu error. This is a check on
the shared-terminal picker, not a general guarantee of compatibility
between versions.

| Second terminal | Result |
| --- | --- |
| Watch | Output only. **Ctrl-]** leaves this viewer without detaching the writer. |
| Request control | The writer presses Ctrl-] and reviews on the host. The request expires after 30 seconds. |
| Rejoin detached shell | Return to an existing extra terminal without opening another shell or replacing the primary writer. Use Left/Right to choose its UUID. |
| Open separate shell | A different prompt with the same writable files and routes. Use `bay terminals` then `bay attach SHELL_UUID` to return. |
| Cancel | No change. |

**Rejoin detached shell** appears when the primary is controlled and
the supervisor reports a detached extra shell. Read the full UUID and
workspace warning before pressing Enter. If someone joins or leaves
during review, reopen the menu. Rejoin never starts a replacement.
A detached shell can still be running a program; inspect the screen
before typing. Older supervisors may require `bay attach SHELL_UUID` instead.

In a folder bound to one Bay, `bay terminals` inspects that running Bay.
An opening default does not resolve multiple bindings here. From
anywhere, `bay terminals demo` or `bay terminals --id UUID` targets one
workspace without opening it. To resume a detached extra shell, use
`bay attach SHELL_UUID --id demo`. The shell UUID comes from `shells`
in the terminal report; it is **not** the workspace UUID.

**Want only the original primary?** Unlike `bay open`, this never
starts a workspace or launches the next entry. In a private host terminal:

```sh
bay terminals --id demo
# Copy primary_launch when primary is true and writer is false.
bay attach --primary 05622363-d8d6-4381-9cec-c88084e75ab4 --id demo
```

Use the launch UUID, not the workspace ID, run epoch or extra shell ID.
It survives detach and changes even if a new prompt opens within the
same run. `null` means no primary. A missing field means the supervisor
does not support exact rejoin. A changed or controlled primary refuses
without a control request. Only host-managed terminals support this.
A successful attach is writable and follows normal reattach checkpoint
policy. Ctrl-] detaches. If the entry exits, held output is still
available, but this client won't request a follow-up shell, even with
`on_exit = "shell"`. Use Open for the configured exit flow.

**Don't know the shell UUID?** Run `bay attach --id demo`, or `bay attach`
in an unambiguous bound folder. Cancel is selected first. Press Up to
review a detached extra shell, Left/Right to switch between shells,
and Enter after reading the workspace warning. Esc cancels. The picker
works even when nobody controls the primary terminal. It never starts
a Bay, replaces an exited shell or takes over the primary. If all shells
are attached or someone connects or leaves during review, check
`bay terminals` and try again. This requires a host-managed terminal.

From the `bay -i` workspace list press **J** or choose **:rejoin extra**
to open the same picker for the highlighted Bay. Press Enter separately
after reviewing the shell ID. Ctrl-] detaches and returns to the library.
The plain console stays read-only. Inside Next open, **J** is a journal
inspection shortcut, not a terminal attachment.

In `bay -i`, press **p** (or type `plan` in the line console). For a
running host-managed Bay, Next open shows `bay attach --primary` with
the exact launch UUID when the primary is detached. It also shows how
many extra shells are attached and a `bay attach` command for each
detached one. These commands refuse to start a replacement.
Use a private terminal. The shell shares the Bay's writable files and
routes. Viewing this list does not request control or open a new shell.
If the run or shell list changes, recheck `bay terminals --id UUID`.

**If a terminal stops reading:** a busy Process, Container or gVisor session can disconnect that terminal without ending the job. Live output shares one 250 ms wait allowance across blocked recipients per supervisor pass. A disconnected viewer loses its scrollback; reconnect to see the current screen. Check `bay terminals` before opening a second shell. Rejoin the primary with `bay` or an existing extra shell with `bay attach SHELL_UUID`. Check what ran before typing a command again.

Hover previews the full consequence without selecting it. Click to focus, then Enter to act. If the pointer previews another row, the first Enter only restores keyboard help. Control and separate-shell help identify the actual writable workspace. Unavailable options explain why. Use Page Down to read each page of long help. Enter can activate a choice only on its last page. Page Up goes back. Resizing, pasting or losing focus resets the choice to Cancel. Escape cancels.

A connection menu ignores input while the terminal reports it is unfocused. To approve a handoff or the last writer's `on_detach = "stop"` prompt, the current writer must press plain **y** with the complete question visible. If the window is too small or changes size during review, the writer keeps control. Resize and retry with Ctrl-]. A declined handoff needs a new request.

**Ctrl-] in Pi and other full-screen programs.** Bay recognizes the
ordinary control byte, xterm `modifyOtherKeys` and CSI-u press forms.
It waits up to 30 ms for an incomplete key while continuing to display
output. A warm attachment restores the application's focus reporting
and xterm `modifyOtherKeys` levels 1 and 2. Other levels aren't replayed.
A reported bracketed paste is not a detach command. If a terminal
doesn't send the shortcut, inspect `bay status --compact --id UUID` in
a host pane before deciding whether to close the view.

With `on_detach = "stop"` the last writer sees whether Stop saves a
checkpoint, how many rolling points will expire by count and how many of
those include conversations. A byte budget may expire additional points.
To inspect or pin a save first, cancel with Esc. A new viewer, shell or
control request invalidates the prompt even if that client leaves again.
When Stop saves, a changed retention review or low-space warning also
requires a fresh **Ctrl-]**. A refused decision leaves the writer attached.
The last writer uses the same one-request Stop receipt check as `bay stop`.
A lost reply does not trigger another save. If Bay reports **Stop
unconfirmed**, check status and History before retrying.
If an older supervisor refuses the new writer request, the writer stays
attached. Review `bay stop --id UUID` from a second host terminal instead.
After approval Bay restores the host terminal, then reports the Stop
checkpoint ID or `no new checkpoint`. A missing conversation warning
means the workspace save succeeded without that conversation. Inspect
History before relying on the save to resume an agent.

While attached, a **Ctrl-]** byte inside a reported bracketed paste
stays in the pasted text. It cannot open a handoff prompt or leave Watch.
Watch discards the paste. The writer forwards it to the application;
this does not make pasted commands safe. If a paste is interrupted before
its end marker and detach stops responding, use a separate host terminal
to inspect `bay terminals` and Stop if necessary.

If the terminal reports a paste or loss of focus, the host cancels
the review. Press **Esc** to return to the application. Bay asks the
terminal to report both events; terminals without bracketed paste
cannot distinguish pasted text from typing.

If the requester leaves, the request expires, or Stop cancels the
request during review, the host replaces the question with **Request
no longer pending**. Press **Esc** to leave that screen. A late **y**
cannot approve the next client. If someone else is waiting, use
**Ctrl-]** again to inspect the new request ID.

## Save and bring back work

Verification and explicitly keyed Create and Reset finish their checks
and release registry, workspace, host and key locks before writing the
reply. A verification report describes what Bay checked, not a reservation
of those points. If verification output fails, repeat the **read**. If
a save or reset committed, inspect History instead of repeating the write.

Stopped checkpoint reports describe a snapshot. Bay releases the workspace
before delivering lists, usage, budget results, manual save IDs and Reset
reviews. If a **budget committed** reply is lost, check `bay checkpoint
usage` for the active limit and `bay checkpoint list` for retained points.
Never repeat an expiry decision just because the output was lost.

While the terminal waits for `reset`, other terminals can use the Bay.
Bay checks stopped state, custody, settings and the reviewed history again
before replacing anything. If the review went stale, inspect the new work
before requesting another reset.

**What settings produced this checkpoint?** In `bay -i`, press **h**, select a point and press **Enter**. **At capture** shows Live or Draft, the barrier and the approved generation. `bay checkpoint list` returns the same `provenance` record, including the image SHA-256 when applicable, a digest of ordered profile pins (`profile_set` in `bay manifest`), and the SHA-256 of the exact approved `bay.lock` bytes. Pending edits to `bay.toml` are not approved settings. Earlier points without this evidence stay **not recorded**. These are historical fingerprints, not a copy of your configuration. Restoring files does not restore permissions, switch barriers or reactivate old profiles. See [upgrade and rollback](#rehearse-an-upgrade-and-rollback) before upgrading an existing history.

**Does that still match?** **Now approved** compares the lock and ordered
profile pins separately when you open Details. A rename can change the lock
even when the pins still match. This does not check installed file contents.
If another terminal changed the selected generation, the comparison is
unavailable; return to the workspace list and refresh with **R**.

**Stop and save are different.** On a Linux Process Draft, `bay stop` freezes the workload and flushes regular files and directories in the private home and project before reporting success. With Manual checkpoints this still happens, but no point is added. With the default policy the Stop checkpoint covers the project, **not** the private home. A large home or slow disk can make Stop take longer. In Live Mode without a checkpoint, the original folder remains your responsibility.

If a flush or required save fails, the supervisor resumes the workload. Check status, fix unreadable files or storage problems and retry. A finished batch cannot be resumed; check its result before rerunning it. If confirmation is lost, inspect status and history first. **Emergency Stop** bypasses the normal save and file flush. No Stop can recover an editor buffer never written to disk, guarantee application consistency or protect against loss of the storage device.

In `bay -i`, press **i** to compare approved and proposed settings and their sources without adopting changes. Arguments, working directory and image values stay hidden. For the complete plan use `bay config refresh -n`. Press **N** on a stopped workspace to rename it. Type the new name, press **Enter**, review the old name, UUID and new name, then **y** to confirm or **Esc** to cancel. A rename preserves the folder and history, clears the name search and advances the approved generation. Review service grants again before use.

Press **u** in the library for a stopped workspace with pending changes. Type `review` to print the complete proposal in the host terminal, including arguments and paths that remain in scrollback. Press **Enter** to defer, or type `adopt` after inspecting the proposal. This uses the same approval as a cold open but returns to the library without starting anything. If inputs change during review, check the updated proposal again.

In `bay -i`, **c** reviews an unnamed checkpoint. Press lowercase **l** for a labeled checkpoint instead. Type the label, press **Enter** to review it alongside estimated retention impact, then **y** to save. **Esc** cancels. A concurrent save invalidates the review. Neither option saves terminal memory or the private home. **C** is different: save once and stop.

If space runs low, the review shows available bytes and inodes before **y**. A change across the warning threshold invalidates the review. At the reserve, Bay refuses the save rather than asking you to override it. Free space and retry. A Stop configured without a checkpoint does not require save space.

A reserve refusal reports the required and available bytes or inodes for the **current write**, not a prediction for the whole save. Bay rounds up to filesystem blocks and keeps 1 MiB free. It checks again after syncing staged history data, before publishing it. A staged file already occupies one of the four inodes required to start a write. These checks cannot reserve capacity against other writers or override quotas. No older checkpoint is evicted to meet a free-space warning.

**Create without opening.** From an unbound folder, run `bay -i` and press **n**. This uses the current host folder, not the selected row. Stop external writers, name the workspace and choose:

- `copy` — Draft Mode, private copy without host exchange.
- `exchange` — Draft Mode with separate reviews for Apply and Absorb. Nothing is applied on creation.
- `live` — Live Mode, offline Process. Writes and deletions affect the original folder immediately once opened.

Review the settings, source digest and included paths (even ignored files and `.git`). Press **f** for inventory, **Y** to create stopped or **Esc** to cancel the review. If another terminal binds the folder first, review its workspace instead. Unlike the console, bare `bay` opens immediately after approval.

Press **E** from any folder, even a bound one, for an **empty Draft** with no host binding or project copy. Open it later by name or ID. Both creation paths select the new workspace in the library and leave it stopped. Use `bay enroll` for other sources or intentional multiple bindings.

Library confirmations use a separate review showing the workspace name and UUID, mode, entry, network and effect. Long values wrap. If the review needs more than one screen, **Page Down** through it; approval is available only on the last page after reading the earlier pages. Resizing, pasting or leaving the window cancels the review. A stale review needs a refresh.

**Choose what to open just this time.** From a bound folder:

```sh
bay --entry shell                 # manual terminal
bay --entry none                  # Start without attaching
bay --entry default               # ordinary Open
bay open --id demo --entry shell  # from elsewhere
```

These requests use the saved folder default without changing the entry
or its receipt. They do not enroll an unbound folder. Use `default` for
the normal settings review; `none` and `shell` use approved settings.
A running application is not stopped by `none`.

On Process, Container and gVisor, `--entry shell` starts the approved interactive shell
or rejoins an existing default or manual shell. It refuses to attach to
an agent, one-shot command or custom shell command. Use ordinary `bay`
to rejoin that terminal. Bay identifies what it launched, not programs
you subsequently started inside it.

**Choose the interactive shell.** In `bay.toml` or `defaults.toml`:

```toml
[lifecycle]
host_shell = "sh"  # /bin/sh -i; default "bash" runs /bin/bash -i
```

Profiles can set the same key under `[settings.lifecycle]`. Check
`bay config explain lifecycle.host_shell` for its source. After review
and adoption, `bay plan` shows `interactive_shell` separately from
`entry_argv`. The choice applies to `bay shell`, the separate shell
in the join menu, shell entries without arguments and successful
`on_exit = "shell"` transitions, including named entries. An explicit
entry command stays independent: Bay never runs its arguments as part
of a manual shell. A warm rejoin keeps the existing process.

In `shell_effects`, compare `active`, `candidate` and `without_override`.
`interactive_shell` is the manual shell command. `default_entry` and
`named_entries` say which entries also use it at `startup` or
`after_success`. A null default or an omitted preset does not use that
setting. Custom arguments are not printed. `guest_managed: true` means
the VM chooses the shell. This is a settings preview, not an image
availability check.

`host_shell` means **host-managed barrier**, not a host terminal. The
program runs inside the boundary and must exist there. A Bash-only
image cannot run `sh`. Enrollment, settings refresh and migration check
the verified OCI tree for the selected executable before approval.
These checks do not execute the image or validate arbitrary custom
commands and their libraries. Launch still checks inside the sandbox.
Choose `bash` or change images; Bay does not substitute shells.
This selects an interactive command, not a new
login account or `$SHELL` environment variable. VM shells are unaffected.

A microVM Draft gives you a separate `/bin/sh -i` at the project root.
A Full VM has just its primary shell; detach the current writer with F6
before rejoining. An independent legacy VM uses its maintenance shell
(`/bin/sh -l` without profile refresh) until Stop. Start can apply its
configured profiles. No override can be combined with a pinned
`--expect` launch.

**Name a shortcut.** Add a table per preset to the host-controlled
workspace `bay.toml`. Global defaults and shared profiles cannot add
presets. For example, if the project contains `src/`:

```toml
[entries.inspect]
kind = "shell"
cwd = "project:/src"

[entries.hello]
kind = "exec"
argv = ["/bin/echo", "hello world"]
on_exit = "hold-output"

[entries.idle]
kind = "none"
```

```sh
bay config refresh -n             # inspect the command, directory and exit policy
bay config refresh --confirm "$review_id"
bay entry list                    # names and policies; no argv or paths
bay --entry inspect
bay --entry hello
bay entry status --entry hello    # after Stop; includes arguments and receipt
bay entry reset --entry hello     # allow this exact command to run again
```

Use up to 32 names, each beginning with an ASCII letter, up to 48
letters, digits, periods, underscores or hyphens. `shell`, `none` and
`default` are reserved. Names are case sensitive. Review values privately:
configuration is not a credential store. `bay config explain entries.hello`
shows the approved and proposed definition. Only approved names run.
Process, Container and gVisor can use these shortcuts. They stay inactive
on VM barriers. Keep native OMP and Pi as the main entry for managed
conversation recovery.

In `bay -i`, **Settings** (`i`, or `settings` in plain mode) shows
added, removed and changed names. Compare the command schedule and exit
behavior there. An `argv changed` or `cwd changed` marker hides the actual
arguments or directory. For a private review of a removed shortcut,
`bay config explain entries.hello` shows its still-approved definition
with `candidate` and `source` set to `null` until refresh. After approval
the name is unknown. Quote dotted names in TOML (`[entries."check.all"]`)
and use the full name in `bay config explain entries.check.all`.

**Open a preset in the library.** Select a stopped Process, Container
or gVisor Bay. Press **P** or search `:Choose preset`. Hover or use
`j`/`k` to see what happens on exit. Home, End and Page Up/Down move
through longer lists. Enter previews the highlighted name; it never
launches it. Read the workspace ID, Live or Draft effect and startup
policy before pressing `y`. Esc cancels. Commands and paths stay hidden:
use `bay config explain entries.NAME --id UUID` privately first if unsure.
Only approved settings apply. The picker does not adopt changes, reset
execution receipts or join an existing terminal. If another client
starts first, refresh and review Open instead.

Before offering approval for an `exec` preset, Bay checks its saved
receipt. **No prior claim** means this command and directory have no
current claim, not that the command never ran. **Previous exit 0**
means a `cold-open` command will run again. A consumed one-shot, an
unknown exit, a failed command or a damaged receipt blocks approval.
The **Preset blocked** panel distinguishes an interrupted command
(signal number), nonzero exit, consumed one-shot, unknown exit and
unreadable receipt. It hides arguments and directories. Scroll to see
the exact private inspection and reset **preview** commands for this
preset and UUID. The panel cannot approve a reset or launch a program.
Reset can repeat side effects and also affects aliases. Check the
workspace and review the shared claims before deciding.
In `bay -i --plain`, type `presets` for the same recovery guidance for
all blocked named commands in the selected stopped Bay. It counts
aliases separately and does not check the default command or whether
the programs are installed. Use `plan` to see all presets.
Use `bay entry status --entry NAME --id UUID` privately to inspect
the command. Different names with identical arguments and directory
share the same receipt. If a reset changes the result during review,
choose the preset again. The supervisor checks eligibility at launch.

**Compare presets after Stop.** `bay entry list --check --id UUID`
reports each approved preset’s `kind` and `blockers` under the same
workspace lock and generation. `directory`, `tools` and `entry_records`
mean Bay could not verify the folder, staged mounts or native session
transition. `receipt_unavailable` means an unreadable command claim;
`replay` means the schedule or previous outcome blocks another run.
Inspect `--receipts` before considering a reset. One blocked preset
returns nonzero after printing all results. Start-only presets have no
terminal checks. An empty blocker list is not a launch guarantee: this
doesn't check global prerequisites, required routes or arbitrary commands.
It never starts a session or clears a receipt.
If controller sockets remain, all four stopped inspections refuse without
a report. Check `bay status --id UUID` before attempting reconciliation.

To compare **all named commands** after Stop without printing their
arguments or directories, run `bay entry list --receipts`. **Next open**
(`p`, or `plan` in the plain library) shows the same replay distinctions.
Alongside each named shell or command, the stopped preview also reports
unavailable directories, tools and entry records. A command with **no
prior claim** can still be blocked by any of these. **Checks unavailable**
means the inspection failed, not that a launch will succeed. Use
`bay entry list --check` after resolving a busy or interrupted workspace.
`commands` excludes shell, headless and default entries. `eligible` only
checks the receipt against the command schedule, not all launch conditions.
Aliases can share a receipt yet have different schedules. A damaged
receipt is `null` and ineligible, with `complete: false` and a nonzero
exit. A recorded failure is a complete result, not permission to retry.
This inspection never resets a command.

**Check preset folders before opening.** On a stopped host-managed Bay,
run `bay entry list --directories`. The report lists preset names, not
paths or arguments. `available` means the folder resolved at the time of
inspection. `unavailable` returns a nonzero exit; check for a missing
directory, symlink or changed mount. Start-only entries report
`not_applicable`. The **P** picker also checks the selected shell or
eligible command before offering launch. Neither check runs a command,
resets a claim or guarantees the folder will still exist at launch.

**Check preset tools independently.** `bay entry list --tools --id UUID`
checks the staged mounts once for all approved named presets while stopped.
The `tools` map uses the same three statuses as `--directories`. Missing
slots block only presets that require them. A broken staged object blocks
every terminal because each would mount it. An unavailable preset makes
the command exit nonzero **after** printing the full map. It omits paths,
tool names and arguments. `available` does not check command receipts,
arbitrary binaries on `PATH` or model access. Verify the affected tool
privately with `bay tool verify --id UUID`.

Before offering **Confirm preset?**, **P** also checks that Bay can
record the command and preserve any previous OMP or Pi session switch.
If **Entry records unavailable** appears, check permissions and inspect
`bay checkpoint list --sessions --id UUID` before changing a selection.
A start-only preset opens no terminal and skips this check.

`bay entry list` also works while attached or detached. Its `when`
is null for shells and headless presets. `bay terminals` reports
`primary_preset` while a named terminal is live, otherwise null.
`primary_shell` is true for a Bay-launched interactive shell, false for another
primary, and null when absent. This describes the program Bay launched,
not what someone later typed inside it.

Before Open or Watch in `bay -i`, check **Current** against the default
entry. A named command that has finished and left you in a shell keeps its
preset name but shows Bash or sh. The review covers this run and primary,
including the current writer and viewers. If the terminal changes, review
again. A stale warm approval never starts a stopped workspace. When a
writer is present, the co-access menu identifies the same primary before
you choose Watch, Request control or Open separate shell.

Ordinary Open rejoins the existing primary, including a named command
or its successor shell. A different name cannot take its place. Close
the current primary before launching another command. `none` is Start,
not a switch. Identical `exec` arguments and directory share one receipt,
even under another name or the main entry. Reset affects every such alias;
it does not undo side effects. Different commands can run sequentially
without stopping a kept-alive Bay. A custom `shell` is repeatable: use
`exec` instead for work you don't want replayed.

**Run a command at the start of each working session.** For Process,
Container and gVisor, use a reviewed `exec` entry:

```toml
[entry]
kind = "exec"
argv = ["echo", "Ready"]
when = "cold-open"
on_exit = "shell"
```

The first Open without an existing primary runs the command. `bay start`
alone does not run it. `bay shell` does not consume it. Reconnect
attaches to the live terminal. Closing the program or its successor
shell and opening again during the **same run** never repeats it.
Use `bay shell` to work manually. After Stop, the next run can repeat
the command only if its last recorded exit was zero.

Omit `when` or use `"once"` for a one-shot command. Both schedules
share the same receipt for the exact arguments and directory. Switching
to `cold-open` explicitly permits repetition after a recorded success,
not after a signal, nonzero exit or missing outcome. Switching back to
`once` does not erase the claim. Use `bay config explain entry` and
review the policy before accepting it. A lost receipt with a surviving
claim marker blocks both schedules. This check cannot detect losing the
whole registry or rolling the registry back to an older backup.

**Can this command run again?** For a stopped host-managed `exec` entry,
`bay plan` and `bay status --json` include `entry_command.receipt` and
`entry_command.eligible`. The latter checks only the command's replay
rule, not directory, profile or network readiness. A corrupt receipt is
`null` and never eligible. An absent `entry_command` means not inspected,
not permission to run. For `inspect_command_before_open`, review
`bay entry status` and the actual files before repeating work. A manual
`bay shell` does not reset the command.

**Stay inside after the agent exits.** On Process, Container and gVisor,
set `on_exit` in the same entry as the command. For example:

```toml
[entry]
kind = "omp"
argv = ["omp", "--auto-approve"]
cwd = "project:/"
on_exit = "shell"
```

Use `bay config explain entry` to compare the approved entry, the edit
and what would replace the entire section if you removed it. Review
`bay config refresh -n` while stopped. The same option works for `pi`
and one-shot `exec` entries, including `[settings.entry]` in a profile.
Omit it to close the terminal as usual, or specify `"close"` explicitly.
A local entry replaces the profile's exit policy along with its command.

**Read the result before returning.** For a short command in a terminal
that would otherwise disappear, choose `on_exit = "hold-output"`.
The attached writer sees the supervised exit status, even on a nonzero
exit, and presses Enter to close. The wait is local to that client:
there is no new shell, no saved output log and no workspace held open
for the reader. It preserves ordinary scrollback, not an application's
alternate screen. A detached terminal has no reader to wait for.
A paused reader can still see the result after Stop if the program
finished first. `receipt not saved` means Bay observed an exit but
could not save the outcome. Inspect the work before resetting the
command. Stop itself is not a program result.
A successful checkpoint cannot recover that exit status. `bay terminals`
continues to report the receipt failure even after a manual or timed save.
Automatic shutdown stays suspended for this run. Use an explicit host
Stop and inspect `bay entry status` before deciding whether to repeat work.

**Program unavailable inside the sandbox?** Bay couldn't find an
executable for that command in the selected environment. Check the
reviewed entry and installed tools there, not the host's `PATH` or your
credentials. A failed launch does not open a fallback shell. For an
`exec` entry, check `bay entry status` while stopped before deciding
whether to reset the claim. A program that starts and then exits with
code 126 or 127 is a different outcome.

**Which link blocked enrollment or a save?** For an unsupported link,
look for the quoted project-relative entry in the diagnostic. Escaped
characters such as `\n` are part of its name. Bay does not print the
target. Relative symlinks may stay inside the tree; non-UTF-8 targets, absolute links,
escapes, cycles and chains over 40 links cannot be saved. All names
of a hard-linked file must be inside the tree. Hard-linked symlinks
aren't supported. Inspect the named entry privately before correcting
it. Don't copy an external target into the project just to pass a check.
Apply and Absorb still require regular files.

**Missing working directory?** For a new host-managed terminal, Bay checks
the configured directory before taking an Open checkpoint or claiming a
one-shot command. If the directory is already missing or reached through
a symlink, restore it or review a different `cwd`. Launch checks again:
if the directory changes during startup, inspect the receipt before retrying.
A warm rejoin keeps its running process, not a newly resolved directory.

`bay plan` and `bay status --json` report `entry_directory` for the default
entry. `available` means it resolved during inspection, not that Open is
guaranteed. For `unavailable`, check the Live binding or Draft tree and
`entry.cwd` for a moved directory, link or changed mount. `unknown` means
stopped custody could not be checked. The next decision can be
`inspect_directory_before_open`; other recovery work takes priority.
`bay status` and Next open in `bay -i` show the warning too.
Stopped microVMs with a configured terminal also check the directory
remembered by that exact entry, including a manual `none` terminal.
`guest_unavailable` means the configured or saved directory did not
resolve safely, or the private terminal record could not be read. A cold
`bay open` refuses before provisioning. Restore the directory or review a
different entry. The check does not predict journal recovery. A separate
`bay shell` or `bay exec` remains available for repair.
Warm runs, guests in VM custody, default root-only VM shells, Full VM
and host-managed entries with no automatic command report `not_checked`.
For named preset folders use `bay entry list --directories` separately.
An older stopped Live registration rooted inside `.git` instead reports
`entry_directory: git_administration`, even for manual startup. Open,
preset launch reviews, preset directory checks, Git status sampling and
WIP sampling are unavailable. Saved command receipts remain readable. Use
`bay checkpoint extract` outside `.git` or export saved work.
The library and desktop show **Root blocked** under Attention; the
workspace still counts as stopped. Desktop alerts count this once.
Plain compact text suggests checking status. Schema-1 compact JSON does
not report root policy; use `bay plan` before opening.

Before taking an Open checkpoint or claiming a new command, host-managed
barriers also check the staged tools, including explicit tool paths in
the selected preset. A missing required slot or damaged pin blocks this
launch without consuming the command. A manual `bay shell` can bypass an
absent command slot, **not** a broken mount. Repair the staged installation
first if a descriptor exists but its object is missing. This does not
predict whether arbitrary commands, loaders or dependencies will run.
A failure after the claim still requires checking `bay entry status`.

Bay also checks native session selection before that save. Even an
explicit primary or successor shell may need to record an OMP or Pi session
switch. If that record is unreadable, Open refuses without taking the
rolling checkpoint or claiming a command. Review the saved selection
before resetting it. Rejoining a running terminal does not select a new
conversation.

`bay plan` and full `bay status --json` report `entry_tools` for the
default entry. `available` means required slots and existing mounts
passed inspection, not that all optional tools are installed. For
`unavailable`, check the configured path and run `bay tool verify --id UUID`.
The next decision can be `inspect_tools_before_open`; earlier recovery
warnings take priority. `unknown` means Bay could not verify stopped
custody. A warm workspace, VM or headless default reports `not_checked`.
In `bay -i`, Next open shows the same guidance. Selecting a named preset
checks its own dependencies before offering approval.

**When you select `shell`:**

- On exit **code 0**, the attached writer gets a fresh interactive shell
  inside the same barrier at the configured directory. Wait for
  `entry finished successfully` before typing. The old terminal's input,
  viewers and pending handoffs do not follow. A new lease replaces the old
  one; the shell can detach and resume normally.
- The original client has three seconds to request the shell automatically.
  Another Open cannot take its place during that interval. Bay checks
  custody, routes and any required Open checkpoint before starting the shell.
  The checkpoint may take longer. An unavailable shell never falls back
  to the host.
- A detached exit, launch error, nonzero status, signal or failed one-shot
  receipt produces no new shell. Ctrl-C is input to the application,
  not a command to launch a shell. `bay shell` and the replacement shell
  never chain into another shell. The ordinary empty-run policy applies
  when the last program finishes.

**One-shot commands.** For host-managed `entry.kind = "exec"`, press **p** for the receipt without showing arguments. Once stopped, `bay entry status` includes the configured arguments and `one_shot`. `unclaimed` means the exact command and working directory have no claim in this workspace. Bay records `claimed` before launch: it might still be running, never have started, or have finished without a recorded outcome. Forced Stop or loss of the supervisor can leave it there. `exited` with `code` or `signaled` with `signal` reports the supervised process, not proof that a requested change succeeded. No claimed command automatically repeats. Inspect the files with `bay shell`, then stop. Only use `bay entry reset` if running it again is safe. This local receipt is not a cross-machine guarantee. VM guests manage their own records.

In `bay -i`, select a stopped Draft with approved host exchange. Press **a** to Apply a current Draft file to the original folder or **b** to Absorb a host file into the private Draft. Use **↑/↓** and **Enter** on a changed path or type an exact project-relative path. **h → a** selects the saved version from History. Suggestions never authorize writes. Live already edits the original and doesn't use Apply.

**Finding a file:** press **Ctrl-F** and type a case-sensitive substring. Only matching suggestions are selectable; an empty result does not turn your query into a file path. Press **Ctrl-F** again to clear the filter and return to exact entry. Use **Home/End**, **Page Up/Down** or the wheel to navigate. **Left/Right** steps through the escaped name when two long paths end the same way. Hover previews without changing the `>` selection; the first Enter while hovering another row returns to the selection. Click to select, then **Enter** for the full review.

**Read the totals before confirming.** `3 writes / Stage: 21 B / Undo: 23 B`
means three destination files will change. Bay stages 21 bytes of incoming
content and protects 23 bytes of existing content for reversal. Deletions
need no staged file; a new sibling has no prior bytes. Skipped files count
toward neither total. Undo shows the costs of the reverse operation.
These are logical bytes, not allocated disk space or checkpoint overhead.

**Several files, one receipt.** Mark paths with **Ctrl-T** or right-click. `+` marks stay selected across filters. **Enter** reviews only the marked files, including marks hidden by a filter, in path order. For two or more files:

1. Review each file. **Enter** includes an ordinary add or replacement. For independent edits choose **s** to use the source or **p** to preserve the destination. Only uppercase **D** selects a deletion. Use a single-file review for Keep both or a staged merge.
2. Review the combined list, destination and checkpoint effects. **Esc** abandons the batch. No file is written during selection. If every choice preserves the destination, there is nothing to transfer.
3. Confirm once with **A** or **B**. One receipt covers the writes, and one Undo reviews their reversal. Other programs can observe individual writes; stop outside writers first. Standalone `bay resolve` shows a command instead of executing it.

- Compare the destination, sizes and modes, including any `absent` side. **i** toggles the exact hashes and review ID. **d** reveals an escaped local text comparison. It can expose secrets on the screen. `-` is the destination; `+` is incoming; `>` marks a wrapped continuation. **Enter** returns to review; **Esc** cancels.
- Only uppercase **A** confirms Apply; only uppercase **B** confirms Absorb. The other direction's key cancels. A conflicting file stays untouched. A changed configuration or file invalidates the review. Use `bay undo RECEIPT -n` to review a reversal.
- Wait for the final confirmation prompt. Bay cancels when input is already queued as it prepares to offer Apply, Absorb, Restore or Undo. Selecting a file, paging, toggling hashes or returning from a diff does not authorize a write.
- **Undo:** in `bay -i` press **e**, choose a receipt, then **u**. Press **d** only in a private terminal. `-` is what's there now; `+` is what Undo would restore. The same view covers interrupted transfers, excluding files already back at their prior state. A journal-only cleanup has no diff. **Esc** cancels; **Enter** returns to review. Only **U** on the final review page confirms. CLI: `bay undo RECEIPT -n --diff`.
- CLI: `bay apply --path hello -n --diff` or `bay absorb --path hello -n --diff`. Text is opt-in, including with `--json`. Protect redirected output. Bay shows a single replacement span between common lines, not a minimal patch. At most 16 files per page, 100 changed lines and approximately 8 KiB per side are shown. A side over 256 KiB skips the comparison.
- **More than 16 paths?** Start with `bay undo RECEIPT -n --diff`. Follow **Next page** to stay on that exact approval: `bay undo --review PLAN -n --diff --diff-page 2`. Use the preview’s `plan_id`, not the receipt being reversed. The same option works with Apply and Absorb. For a resolved transfer use the verb in `confirm_with`. `diff.page` starts at 1, `diff.pages` counts groups and `diff.omitted` counts paths outside the displayed group.
- `--review` requires `-n`, rechecks the whole transfer, never executes and does not restart the 15-minute clock. Do not repeat file choices or other selectors. Changed inputs, an expired plan or a completed transfer require a fresh inspection. Without `--review`, each invocation builds a fresh preview. A blocked preview has no approval ID.
- In the console Undo review use **[** and **]** to choose a group before **d**. Page Up/Down scroll within the displayed text. **Confirmation always covers the whole review**, not just that group. Undo never accepts a partial `--path` selection.
- Binary or invalid UTF-8? The diff shows the first differing byte offset (counting from zero) and how many bytes come out (`-`) and go in (`+`) between the common prefix and suffix. Multiple edits can include unchanged bytes inside this span. A partial comparison is **not** a complete review. Never infer an empty change from missing text.
- For peer changes, only `diff` and `local_diff` withhold binary contents. Keep the recipient's `accept-change -n` preview private: `old_hex` and `new_hex` include the actual bytes.


**Two Drafts, one destination.** Look for the selected name and UUID and warnings about shared or nested originals. An incomplete inventory is not proof of exclusivity. For machine readers, `selected_draft.shared_source_with` is advisory: `null` means unknown. Bay excludes overlapping exchanges during the write. If another writer wins, check `bay exchange receipts --id NAME` and preview again. An old confirmation doesn't authorize the new file. A committed receipt with a protection or cleanup warning means the file transfer already happened. Check History separately; do not repeat Apply.

**Standalone Resolve is review-only.** In a bound folder run `bay resolve`, or pass `--id NAME`. Choose **a** for Apply or **b** for Absorb. Pick a regular file with conflicting or destination-only edits, or start with `bay resolve --path src/parser.rs` to review only that path. Press **r** for the choices below. After checking the revised preview, **Enter** prints the exact command for a separate transfer. It does not run it. **Esc** cancels. Without an interactive terminal use `bay resolve --direction apply --path src/parser.rs -n` or its Absorb equivalent.

A blocked text preview gives a separate read-only `bay resolve` review
for each conflict. It keeps the workspace ID, direction and `--from`
point. Dropping `--from` would select today's Draft. For non-ASCII names
use the actual filename with `--path`, not the escaped display text.
Reviewing one path never approves the rest of the batch.

**Resolve in the console.** On the last page of a conflict or destination-only edit, press **r**. Apply changes the **host**; Absorb changes the **Draft**. A decision is not approval: check the new preview and separately press **A** or **B**. A stale review or occupied sibling blocks the write. Keep the receipt for `bay undo`.

- **p** keeps the destination and **Esc** defers. Neither changes the files or marks them agreed.
- **s** uses the source, replacing independent destination edits or bringing back a missing file. If the source is absent, only **D** selects deletion. Check which side loses its file.
- **k** keeps both when both files exist. Type an unused sibling path or press **Tab** in the empty field to fill in an editable suggestion. For `src/parser.rs`, Apply suggests `src/parser.draft.rs` and Absorb suggests `src/parser.host.rs`. For `README`, the suffix goes at the end. **Enter** previews the path, not a write. Bay refuses an occupied name rather than replacing the file or picking another name. The separate transfer adds only the sibling; it leaves both originals alone. A new file can affect builds. **k** also works directly from the conflict review.
- **m** previews a manual text merge for conflicting edits with a known base. Give the absolute path of the private directory described under **Manual text merge** below. **d** now compares the destination to `result`, not the unmerged source. Only the destination receives that result. Review a separate transfer if you want the two sides to agree.

**Review the right Draft.** The `Review reversal` line on a committed Apply or Absorb includes the workspace UUID. Keep `--id UUID` when copying the Undo preview, especially if another Draft shares the original. The same applies to Resolve instructions after a conflict.

The console checks for other exchange-enabled Drafts sharing or overlapping
the original when you open an Undo or interruption review, not just when
you first Apply. If it cannot check, it says so. This is an advisory
snapshot, not a lock. Undo Apply writes the original; Undo Absorb writes
only the selected Draft. Neither rewrites another Draft's private copy.

When the original is busy, Bay can identify a single selected file from your request or the saved review. The escaped name is for display, not shell input. It is omitted for multiple selections, directory scopes and invalid or long paths. Inspect receipts first. Use your original options and actual filename for a new preview, not a previous confirmation.

Apply, Absorb, Resolve and Undo need a stopped Draft with no pending ownership transfer, settings change, migration or checkpoint recovery. Even opening a preview will not clear those holds. Finish the outstanding operation first; do not remove its files. You can still inspect a stopped Draft’s local exchange receipts during a transfer hold.

**Can someone else work while I read the preview?** Yes. Bay releases
the Draft and original before printing the transfer review or asking
you to type a confirmation. The prompt does not reserve either folder.
Bay reacquires the stopped Draft, checks its approved settings and
revalidates the exact transfer before writing. If another terminal
starts the Bay, changes the approved settings or edits a selected file,
stop and inspect again. A stale review never becomes a fresh approval.

**Which checkpoints could expire?** Transfer previews separate count-based losses **before the write** from additional losses **only if Apply matches the current Draft and moves protection**. An encrypted session warning names the checkpoint, not the conversation. With one rolling slot, a match can expire the save made immediately before the write. A byte budget can retire more points than the count predicts. In JSON see `request.checkpoints` when the transfer can affect history. A changed rolling queue, protection, pin set or budget needs a fresh review. Undo does not move protection, but it can trigger its own configured pre-write save.

**Did Apply move protection?** In `bay -i`, **Matched** means the host and current Draft matched in full and Bay protected the new checkpoint. **Protection unchanged** can still mean the selected file was successfully applied. Open the full notice (`!` in the library, Enter in History) for the receipt and protected ID or reason. If cleanup is pending, the new protection already committed. **Protection unconfirmed** means a storage error prevented Bay from confirming which checkpoint is durable. Inspect History rather than repeating Apply.

If an earlier version left both a settings update and an exchange interrupted, start with `bay config recover -n`. Check `pending_exchange` and the settings effect. Confirm the reviewed settings recovery first. It leaves the exchange pending. Then inspect the exchange receipt and review Undo separately.

**If Apply or Absorb loses its reply**, stop the Draft. Press **e** in `bay -i` or run `bay exchange receipts` for local records, newest generation first. `bay exchange receipts PLAN_ID` looks up an exact record without opening the host tree or authorizing another write. Previews alone are not receipts. A missing record is not permission to retry. Inspection still works with exchange disabled; it never re-enables writes.

Bay attempts matched protection **before** printing a new Apply receipt.
A broken pipe cannot skip that check. A crash between transfer and
protection still can. A delivery failure names the exact receipt to
inspect. Committed replies do not hold the Draft or host lock; another
Bay may already have changed the destination by the time you read one.
If the console reports **Already committed**, this confirmation made
no new write. Check for a later Undo or a newer receipt before assuming
either tree still matches the old result.

- `pending: true` means the transfer may have written some, all or none of its planned files. A stopped Draft shows the block in `bay status`, `bay plan` (`exchange_block`) and the **p** preview. Review `bay undo PLAN_ID -n` before proceeding. Recovery produces a separate receipt with `recovery: true` and `undo_of` pointing to the interrupted plan. If Undo itself was interrupted, recover that interrupted Undo first: this returns to the state before the reversal, not before the original transfer.
- `pending: false` records a committed operation. `reversed_by` identifies a later Undo. This is not a comparison with today's files, proof of checkpoint promotion or permission to overwrite a later edit. Inspect `bay checkpoint list` separately.
- After recovery, looking up the interrupted ID returns the **recovery receipt**, not a successful original write. Check `recovery`, `id` and `undo_of`. Never reverse the recovery itself: doing so could reintroduce only part of the interrupted transfer. Review a fresh operation instead.
- Repeating `bay apply --confirm PLAN_ID --json` can execute an uncommitted approval. Only use it if you still approve the change. `already_committed: true` returns the existing receipt without repeating the write or advancing protection.

**Undo in `bay -i`.** Press **e**, select a record with **j/k**, then **u**. Check the destination, paths, current and replacement hashes, and any pre-write save. Undo of Apply changes the host; Undo of Absorb changes the private Draft. Stop external writers and watchers first. Page through all changes, then press uppercase **U** to confirm on the final page. A later edit can block the whole reversal. An interrupted operation must be reconciled first. If every affected file already has its original contents, recovery can clear the outstanding journal without replacing files. Undo does not rewind protected checkpoints or publish to Git.

After a batch controller crashes, emergency shutdown waits up to three seconds for its abandoned scope to drain. With the workspace locked, Bay retires only an absent or verified empty scope. It never uses saved paths to signal a process. An invalid receipt or surviving workload still blocks clearance. Preserve the registry and investigate rather than deleting the scope record.

**Emergency stop from a trusted host terminal:** `bay emergency-stop NAME` stops a terminal, `bay exec` or adapter command in that workspace without a Stop checkpoint. `bay emergency-stop --all` also covers registered Trials. Check `BAY_HOME` first. Stop new launches: this is a sweep, not a persistent lockout. Bay asks each reachable controller to stop its own workload, then checks workspace release and scope removal. The report lists UUIDs; nonzero means shutdown was not fully verified. An absent or invalid entry does not prevent other valid entries from being checked. An interrupted adapter run reports `cancelled` without a Stop checkpoint; saved files are not rolled back. This does not stop external agents, other registries or legacy guests. For a VM in custody, use its individual stop command.

Bay attempts shutdown across the selected registry, including Trials,
before waiting for route withdrawal. It prints the report afterward, so
a broken output pipe cannot skip later targets or leave revocation waiting
on the terminal. If reporting fails, check `bay status --id UUID` and
`bay policy list --id UUID` from a working host terminal. Do not infer
success from silence.
A Trial with missing, unreadable or mismatched registration still gets a
shutdown attempt. Its UUID appears with `Trial registration unverified`
and the sweep exits nonzero even when the workload stopped.

**Resolve several files together.** Use each exact project-relative name once. The source is the Draft (or `--from POINT`) for Apply and the host for Absorb. For example, take the Draft's conflicting parser, keep the host's edited README, accept a deletion and include one ordinary change:

```sh
bay resolve --direction apply --use-source src/parser.rs \
  --keep-destination README.md --accept-deletion obsolete.txt \
  --path tests/parser.rs -n --diff
bay apply --confirm PLAN_ID
```

Repeat flags to include more files. Only named files are reviewed. `--use-source` needs an existing source and a conflict or independent destination change. It never selects a deletion. `--keep-destination` preserves a conflict or independent edit without advancing its base. `--accept-deletion` requires an absent source and an existing destination. `--path` adds ordinary files; a remaining conflict blocks the entire batch. Omit files to leave them out. Directory scopes and single-file `--choice` cannot be mixed with these decisions. Use separate reviews for Keep both or a staged merge.

Review every path, especially automation and deletions. Stop external writers first. A change to even a skipped input before confirmation invalidates the review. One successful transfer gives one receipt; Undo reverses only its writes. Files can become visible individually. After interruption check `bay exchange receipts` rather than repeating the transfer.

**Automation requires a named review.** A broad Apply or Absorb preview
doesn't authorize replacing a recognized automation file. For example,
run `bay apply --path tools/justfile -n --diff` or select that file in
the console. Review its effect on the next build, install or editor
launch before approving. This also covers executable bits on either side,
dot paths, common build entry points, package manifests and lockfiles,
shell scripts and editor workspaces such as `dev.code-workspace`.
Conventional names match regardless of ASCII case. Bay doesn't parse
your build system: an unmarked file can still run code. Undo and
interruption recovery retain older warnings and add newly recognized
ones. If an update changes a warning, review again before confirming.

**Possible renames.** Review the old and new paths together. Bay links
an addition and a deletion with identical contents and permissions when
there is one match in your selection. The hints do not establish intent.
Duplicate matches show as ambiguous. An edited or unselected counterpart
may have no hint. The CLI includes `rename_hints` in JSON when applicable.
In the console mark both paths; review the addition and explicitly choose
**D** for the deletion. Cancelling either cancels the batch. The two writes
share a receipt but are not an atomic filesystem rename.

**Portable transfer names.** For additions, replacements and merges,
Bay compares the selected names and parent components with directory
entries on both sides. An existing file must have the exact spelling
shown, even if a filesystem would accept a different spelling.
`Straße` and `STRASSE` collide, as do composed and decomposed
spellings of `é`. Bay refuses an ambiguous transfer rather than renaming
a file or changing a selected path. Names that cannot be read as UTF-8
in those directories also block this check. For a saved Apply, the
source is the selected checkpoint, not the current Draft. Bay also
checks deletions before writing so a name collision won't prevent
recreating the deleted file. Undo checks its destination again.
If recovery reports a spelling change or collision, leave the transaction
pending. Stop outside writers. Preserve the independent file under a
distinct name, or restore the original spelling through a temporary
unused name on a case-insensitive volume. Verify both files and request
a **new** `bay undo RECEIPT -n` review. Never delete the journal or
repeat the original write. These checks supplement no-overwrite creation;
they cannot serialize edits from programs outside Bay or predict every
filesystem's naming rules.

**Generate a three-way candidate.** Use a stopped Draft with exchange enabled. Prepare a new private directory outside the registry and all projects. Put the exact last agreed file in `base` there. Do not create `result`. For example, with a trusted matching copy in `$HOME/private-backup/parser.rs`:

```sh
stage=$(mktemp -d "$HOME/bay-merge.XXXXXXXX")
cp "$HOME/private-backup/parser.rs" "$stage/base"
bay resolve suggest --direction apply --path src/parser.rs --merge-dir "$stage" -n
# Review the inputs, output path and overlaps, then substitute the suggestion_id.
bay resolve suggest --direction apply --path src/parser.rs --merge-dir "$stage" --confirm SUGGESTION_ID
# Inspect and edit "$stage/result" in a trusted editor.
bay resolve --direction apply --path src/parser.rs --choice merge --merge-dir "$stage" -n --diff
bay apply --confirm PLAN_ID
```

The first approval creates only a new private **plaintext** `result`.
It cannot authorize Apply or Absorb. Non-overlapping line edits are
combined automatically. With `overlaps: true`, edit the marked sections
in staging. The first block is the **destination**, then the last agreed
base, then the **incoming** version. For example, during Apply:

```text
  <<<<<<< Host (destination)
  timeout = 45
  ||||||| Last agreed base
  timeout = 30
  =======
  timeout = 60
  >>>>>>> Draft (incoming)
```

Absorb reverses Host and Draft. Apply from a checkpoint labels the
incoming block with its Draft point ID. The preview names both sides
even for a clean merge. Remove all markers and inspect the final diff.
Recheck both inputs if they changed while you edited. Bay never overwrites
an existing `result`. Keep the directory private through transfer, then
remove it when you no longer need it.

Use `absorb` throughout to target the Draft, or `--from POINT` on both suggestion calls and the Resolve review to take input from a saved Draft. Suggestion inputs must each have at most 4096 lines, no conflict markers and satisfy the text limits below. For larger line counts, prepare the result manually.

**Manual text merge.** For a stopped Draft, review `bay apply -n` or `bay absorb -n`. In a separate private directory (0700, outside the workspace and host project), put the last agreed file in `base` and your manually edited combination in `result`. Use a trusted copy or extract a matching checkpoint. Compare both sides yourself; Bay checks the base digest, not whether your edit is correct.

```sh
bay resolve --direction apply --path src/parser.rs --choice merge --merge-dir "$HOME/private-merge" -n
bay apply --confirm PLAN_ID
```

Use `absorb` in both commands to change only the Draft. Review the source, destination and result hashes before confirming. Keep staging unchanged until confirmation. Each file must be regular UTF-8 text without NUL, at most 256 KiB. Missing bases, mode conflicts and standard unresolved conflict markers are refused. The destination retains its permissions. Merge never marks unlike copies as agreed. `bay undo RECEIPT -n` works without the staging directory.

From the host:

```sh
bay checkpoint --label 'before review'
bay stop
bay checkpoint list
bay checkpoint list --cause stop
bay checkpoint verify --all
bay checkpoint usage
review=$(mktemp -d)
bay checkpoint extract origin --out "$review/beginning"
bay apply --path hello --dry-run --json
```

Review the direction, paths and content. `bay apply --confirm PLAN_ID` commits the reviewed Draft → original change. **Absorb** goes the other way. Resolve divergent edits before overwriting either side. `bay restore POINT -n` previews recovery, `bay restore POINT --confirm PLAN_ID` executes it. Keep the receipt for `bay restore --undo RECEIPT -n`. Re-review if inputs change. A running shell is not a checkpoint; after a crash, saved files can survive but process memory and unflushed edits cannot. `bay emergency-stop` skips the stop checkpoint.

In a Git project, select each file explicitly. Apply does **not** copy `.git`, stage, commit or push. A change only on the destination stays there unless you explicitly Resolve it. When Apply leaves the project trees matching, Bay protects a new paired checkpoint; each side retains its own Git metadata. Undo reverses the approved writes, not the protected recovery point. A partial transfer that leaves differences does not promote protection.

Restore and Undo identify the receipt **before** releasing the workspace
but do not wait for the terminal to accept it while holding that lock.
Another restore can finish before you see the first reply. Use the ID in
your reply, not whichever receipt now appears first. If the workspace
changed, Undo refuses rather than overwriting later work.

**Check saved work before moving it.** On a stopped workspace, `bay checkpoint verify --all` reads every retained manifest and its referenced data, including paired components, sealed session bytes and the previous files kept for Restore Undo. It reports the UUID and checkpoint count only after all pass. Receipts are not extra checkpoints. A verified receipt does not mean Undo is applicable: the history must still be current and the files must match the result of that Restore.

The check does not decrypt sessions, check independent backups, inspect a fork’s ancestry or compare the latest working files. `bay checkpoint verify POINT` checks one save. A successful `list` is not a data check. Full and incremental exports run the same complete history check. If it fails, preserve your newer working files and the registry separately before attempting recovery. Do not reset history or overwrite your last good kit.

**Apply earlier work without rewinding your Draft.** On a stopped, exchange-enabled Draft, run `bay apply --from POINT --path hello -n`. Use a retained ID from `bay checkpoint list`, not a label. Bay stages the full saved workspace privately, even for one path; allow space for that copy. A paired point supplies the Draft side only. Compare the incoming and host bytes. If they conflict, use `bay resolve --direction apply --from POINT --path hello --choice source -n` to review replacing the host version. Confirm with `bay apply --confirm PLAN_ID` alone. Omit `--from` or use `current` to apply today's Draft instead.

A missing, expired or replaced point invalidates the preview, even if a new history also has an `origin`. An enabled pre-Apply save captures today's Draft, not the selected point. This save can expire the selected point after verification; the staged files still supply the approved transfer. Protection moves only if the host now matches today's entire project. `bay undo RECEIPT -n` works independently of the selected point.

In `bay -i`, press **h**, select a checkpoint, then press **a** and type one exact file path. Review the host destination, operation, permissions and SHA-256 digests. **A** applies that change to the host; other keys cancel. A deletion removes the host file. A conflict or host-only change requires a separate Resolve review. Copy the receipt for `bay undo`. Unlike **t** (Restore path), **a** never edits the Draft.

**When will Bay save?** `bay status` and the `checkpoints` object in `bay plan` show the approved triggers after overrides. `bay config refresh -n` shows both active and proposed triggers. `retain` counts rolling points, not protected or pinned saves. The [preset table](../design/checkpoints.md#what-is-saved-and-when) describes the events. A configured trigger does not grant an operation: for example, receiving a note never edits the project or triggers `peer-accept`.

`interval_minutes` defaults to zero (off). A running terminal coalesces
missed intervals. Before skipping an unchanged tree, Bay verifies the
prior checkpoint and rechecks the current files, even without filesystem
notifications. A late edit detected during that check fails the save
rather than reporting the previous point as current.

A waiting Stop takes priority. If a timer fails, `bay terminals` reports `error`; fix the cause and make a successful manual checkpoint or wait for the next successful timer. Until then empty or idle shutdown is suspended. A failed Stop does not silently fall back to an unsaved exit.

If a running supervisor attempts a manual checkpoint and it fails, the
same warning and shutdown hold apply. A failed **operator Stop** leaves
a separate warning for the rest of that run, even after the requesting
terminal closes. A later successful checkpoint does not prove the private
home can be flushed. Check `bay terminals NAME`, correct the failure and
retry `bay stop NAME` explicitly. If the warning says **Checkpoint & Stop**,
use `bay stop NAME --checkpoint`. A rejected preview or stale confirmation
is not an attempted Stop. These live warnings do not survive controller loss.

**Stop cleanup unverified** is different: the controller reached teardown
and disconnected terminal clients. A save may already be committed.
Do not attempt another Save or Stop. The controller only accepts status,
terminal census and owner-bound emergency shutdown while holding the
original workload scope. Run `bay emergency-stop --id UUID` and verify
shutdown and History before reopening. Emergency shutdown creates no
additional checkpoint.

For a stopped workspace, `bay checkpoint extract POINT --out NEW_DIRECTORY`
writes a separate verified project tree without changing your current work.
Append `--host` for a point that captured a host component. Use an absolute
new path under a private directory outside the registry, original workspace
and current folder shortcut. A remap can make a previously valid destination
ineligible for `--verify`. Both operations check visible ancestor identities
as well as path prefixes; don't rely on detection of hidden mount aliases.
Never execute extracted code without review. This is not an export of the
private home or conversation history.

If publication succeeds but Bay cannot confirm the final location or
directory sync, it reports uncertainty and does not remove the copy.
Locate it before retrying. Use `--verify` with the original component
and source pin to check the recovered contents, not just the folder name.

Choose a normal directory, not `.git` or a path under it (any ASCII
capitalization). The same restriction applies to inherited extractions,
new sources and bindings, Live startup, host exchanges, `bay init`,
private `bay import --out` directories (including `--vm`) and new
registries made by `bay group fork`. A normal
worktree **containing** `.git` is fine. A private copy may contain saved
Git files. For older registrations rooted inside `.git`, inspect saved
points or export them to a safe location instead of resuming work there.

This is a path check, not Git discovery. A bare repository or an external
Git directory with another name is not reliably identifiable. Never use
either as a source, workspace or recovery destination. Keep other writers
stopped and don't move parent directories during publication.

Run a fresh enrollment preview after upgrading. Enrollment checks both
the source and any independent `--bind` directory before registering a
Bay. Replacing either invalidates approval, even for an empty Bay with
only a shortcut. After registration the shortcut follows the path; it
never moves exchange authority to a replacement directory.

**Preview recovery without writing the output.** Append `--dry-run`
or `-n` after the component option to verify the saved data and check
the destination without creating any directories. For example:

```sh
bay checkpoint extract POINT --out "$private/review" --paired -n
bay checkpoint extract RECEIPT --out "$private/previous" --receipt -n
bay ancestry extract POINT --out "$private/inherited" --host -n
```

`required_bytes` and `required_inodes` include the safety margin.
`new_inodes` includes the output directory and, for a pair, both child
directories. An `insufficient_*` value of `true` means the estimate
exceeds available capacity. `null` means the filesystem did not report
an inode limit. Drop the preview flag to extract. Bay checks again.
Preview refuses interrupted history rather than finishing recovery.
In `bay -i`, History shows the same byte and inode requirements after
you enter a new destination for Extract workspace, Extract host or
Extract both. Esc cancels without creating the directory.

**Pin the source when the name may be reused.** After a history reset,
`origin` means a different Beginning even if the files are identical.
Keep `source_sha256` from the preview and use it for the copy and for
checking an existing directory after a lost reply:

```sh
bay checkpoint extract origin --out "$private/start" -n
bay checkpoint extract origin --out "$private/start" --expect-source "$source_sha256"
bay checkpoint extract origin --verify "$private/start" --expect-source "$source_sha256"
```

The pin identifies the saved workspace, local or inherited history,
point and selected side, or the retained Undo receipt. It does not
reserve space, grant access or bind an output path. New unrelated
checkpoints do not invalidate it. If the source changes, inspect a
new preview rather than automatically accepting the new Beginning.

**Bind the output location too.** Use the preview's `plan_id` instead of
the source-only pin when a script needs to copy to the exact reviewed
destination. For example:

```sh
bay checkpoint extract origin --out "$private/start" -n
bay checkpoint extract origin --out "$private/start" --confirm "$plan_id"
```

This checks the saved source and side, registry owner, selected Bay and
settings generation, absolute output path and parent directory identity.
On filesystems without creation timestamps, a parent metadata change can
require a new preview. This also works with `bay ancestry extract`. It
never overwrites a destination. It is not a one-time token: if the copy
is removed, review again before repeating. Use `--expect-source` rather
than `--confirm` with `--verify`.

Before extracting a checkpoint tree, Bay checks free space at the
destination. Each independent file counts in whole filesystem blocks.
Hard-link aliases share one allocation; directories and symlinks need
their own inodes. The check leaves a margin of 1 MiB and four inodes
(where reported). This is not a reservation: metadata and concurrent
writes can still exhaust space.

**Btrfs sources.** A read-only snapshot can preserve an earlier view
while you edit the original. It does **not** contain the contents of
nested subvolumes. Bay refuses the empty placeholder left behind by
Btrfs, even if you select just that directory for enrollment. Go back
to the source, inventory each subvolume and save each root separately.
Do not delete the placeholder or copy it as an empty directory to
silence the warning: neither recovers the omitted files. An ordinary
empty directory is valid. Bay does not automatically create native
snapshots or flush your applications. Keep writers paused for an
ordinary cold capture, and keep a backup on separate storage.

**Sparse recovery.** Extract, Restore, Undo, encrypted Draft recovery
and cold guest transfers can leave large runs of zeroes unallocated
on filesystems that support sparse files. The transfer still carries
the logical bytes, including zeroes. Bay verifies
the resulting bytes, length and hard links, not the original allocation
map. An originally preallocated file may need more space on a later
write. Free-space checks still budget the full logical size before
extraction. This does not change checkpoint retention or archive formats.

Live enrollment records the original folder’s device and inode and, where
available, its creation time. A changed or unavailable recorded time blocks
access even when the directory number matches. Older bindings without a
timestamp keep their previous checks; a successful Restore records the
replacement folder’s own identity. Editing files does not change this binding.

**If the original Live folder disappears**, keep the registry intact. From another folder use `bay checkpoint list --id UUID`, `bay checkpoint verify --all --id UUID`, then `bay checkpoint extract POINT --id UUID --out /absolute/private/new-copy`. These file operations can use settled history without the original. A moved Live directory is not a valid extraction destination, even under its new name. Use the registry's mount or a separate filesystem, not a second mount of the same filesystem. Keep the destination parent stable while extracting. Recovery does not rebind a replacement, grant access to it or enable in-place Restore. Pending recovery still requires the approved original.

For a managed conversation, `bay checkpoint verify POINT --include-session --id UUID` can authenticate the saved package with its local key even if the original folder and working journal are gone. This does not import or select a conversation. `--key` still needs all registered Live roots present to establish that the external file is outside them. Restore, including `--session-only`, still needs the approved Live directory.

**Retire a local workspace without losing it.** Stop the Bay, withdraw broker grants, remove peer channels, resolve dependent Trials and back up anything irreplaceable first. Quarantine moves the private registration to `$BAY_HOME/trash/UUID` on the same filesystem. It does not delete or modify the original folder, free space, apply a Draft, revoke external grants or transfer ownership. History and tool pins remain. Never edit the trash directory directly.

```sh
bay trash put demo -n
bay trash put demo --confirm PUT_PLAN
bay trash list
bay trash restore UUID -n
bay trash restore UUID --confirm RESTORE_PLAN
```

**Did the move finish?** If a confirmed trash command reports that it
committed but could not print the result, inspect the UUID in `bay list --json`
after Restore or Recover, or `bay trash list` otherwise. Do not repeat
the write. A visible move with unconfirmed durability is different: check
both lists and resolve storage errors before continuing. A slow report
does not keep other Bays locked.

**What will Purge lose?** In `trash list` and the reviewed workspace,
`session_points` counts checkpoints carrying an encrypted conversation,
not distinct chats. `incomplete_sessions` counts recorded omissions;
`restore_receipts` includes Undo data from earlier histories. These
counts do not verify a backup. Purge removes the private home too.
For a recovered fork, add the separate `ancestry` counts: its fresh
Beginning does not include the inherited history. If this inventory
is unavailable, Bay refuses Purge. Restore the quarantined workspace
and inspect `bay ancestry --verify --id UUID` before proceeding.

`logical_bytes` and `allocated_bytes` count entries by name.
`unique_allocated_bytes` counts hard-linked blocks once per inode;
`linked_elsewhere_bytes` is the subset with other names outside this
private tree. Purge does not remove those names. Clones, filesystem
snapshots and open files can keep other blocks allocated too.

**Stop recurring Git uploads separately.** A ready or paused WIP
policy blocks quarantine. Check `bay wip status --id UUID`, then use
`bay wip unschedule --id UUID --policy POLICY_UUID`. Remove any external
timer too. Revoking an agent's broker grant does not cancel that policy.

If an older installation already quarantined a scheduled Bay, `bay trash
list` directs you to `bay trash unschedule UUID -n`. Check the name, UUID
and policy state; use `bay trash unschedule UUID --confirm PLAN` to
disable that exact policy without restoring the Bay or contacting Git.
Review Restore, Recover or Purge separately. If Bay cannot read the
policy, resolve the storage problem before continuing.

Git recovery data lives **outside** the quarantine. Purge leaves this
private data on disk but removes the registration needed for `bay wip`
and `bay clone --wip`. Restore and preserve any needed saves first.

For a folder shortcut, compare `review.opening.before` and `after` on
Put, Restore or Recover. `selected_native` is the UUID that would win
folder selection, not a readiness check. Null means no unique native
choice: check `bindings`, `legacy_bindings` and `fallback_default_valid`.
Removing a shortcut can expose a parent. Returning a Bay can reactivate
its saved preference or make a formerly unique choice ambiguous. Bay
does not rewrite preferences, even on purge. After a change, run
`bay default --show` in that directory before opening. Use `--id` when
in doubt. A redirected or inaccessible shortcut gives `status` instead
of a prediction. Recover can also report `unavailable` if the opening
records or legacy VM inventory cannot be read; it still checks the
workspace identity and ownership before returning unfinished work.

Press **Z** in `bay -i` or type `trash` in the plain console, even if
the active library is empty. This separate list shows quarantined names,
modes and UUIDs without opening project files or starting a Bay. Each
entry suggests a preview: `revoke` for an orphaned approval first,
`recover` for unfinished work or `restore` for ordinary return. Replace
`UUID` with the ID shown. `bay trash list` reports this as `next_review`
(`null` if unverifiable). If history is busy or details cannot be read,
`details_unavailable: true` replaces the counts and sizes for that entry.
Other Bays remain visible. Refresh after withdrawal. A suggestion does not
check all restore conditions or authorize a change.
A committed purge awaiting cleanup shows
only the UUID and directions to `bay trash list`, never a confirmation
value. Close and reopen the list to refresh it.

If cleanup stops after removing the private tree but before recording
completion, the entry still appears as `purging`. Run `bay trash list`
to obtain its `retry_confirmation`. For that same UUID only, resume
with `bay trash purge UUID --confirm RETRY_CONFIRMATION`. This finishes
the existing decision, not a new approval. A replacement directory blocks
cleanup. Do not recreate missing directories or remove registration files.
New decisions also compare directory creation time when the filesystem
provides it. A previously recorded time must remain available and match.
Older decisions and filesystems without that value use device and inode.
If the completion receipt became visible but its final directory sync
failed, the entry may already be absent. After resolving the storage
error, retry the original confirmation for that same UUID to sync it.
This applies to **cleanup unconfirmed**, not a lost output reply.

Quarantine, restoration and permanent removal require a stopped Bay
with settled history and no pending host exchange. A busy checkpoint
store, unfinished capture or Restore, conflicting Live marker or unreadable
exchange journal blocks the operation even with an old confirmation.
These commands never finish another operation to make a review succeed.
Keep both trees intact, finish recovery and obtain a fresh preview.

**Already in quarantine on an older host?** If an unfinished capture
or exchange blocks restoration, preview `bay trash recover UUID -n`.
Check the cleanup indication and pending exchange ID. Confirm with
`bay trash recover UUID --confirm PLAN`. This only brings that stopped
registration back into the library. It does not finish the interrupted
operation, grant access, start a shell or edit the host. If the review
showed `checkpoint_cleanup`, run `bay checkpoint list --id UUID` **first**
without any filters. With both operations pending, this can clean up the
abandoned capture and then refuse the listing because an exchange remains.
Inspect `bay exchange receipts --id UUID` and review `bay undo PLAN_ID --id UUID -n`
separately. Check `bay plan UUID` before opening. Settled Bays still use
`bay trash restore`.

Use the full UUID from the list. Resolve name collisions by renaming the active Bay first. Each review lists affected groups and their revisions. A membership change requires fresh approval. Quarantine blocks those group backups until restoration or a membership update. Purge leaves the missing UUID in the selection; a new workspace with the same name cannot replace it automatically. Live restoration rechecks original folder identity and ownership. To **destroy the quarantined copy including protected checkpoints and pins**, review `bay trash purge UUID -n` separately, then `bay trash purge UUID --confirm PURGE_PLAN`. Never automatic. Byte counts sum entry lengths and allocated blocks, not guaranteed reclaimable space. Shared executable objects are collected separately. If cleanup was interrupted after the purge decision, `bay trash list` shows `purging` and the confirmation for retry; that decision cannot be undone.

In `bay -i`, select a Bay and press **h** for History. Press **f** to see only the selected event type, such as `manual`, `stop` or `apply-matched`. **R** refreshes the filtered list; **f** again shows all points. If the last matching point expires, History shows all points and explains why. The selected stop shows its reason, including whether the operator explicitly requested a checkpoint. The CLI `--cause` filter matches the exact cause, not a label, and returns an empty array when none match.

History and plain `history` refuse a busy writer, pending collection
or interrupted Restore instead of waiting or repairing the store.
After a running Bay refuses Stop for lack of checkpoint budget, you
can still inspect the published index and raise the limit with **s → L**.
A failed refresh closes the list. If you just saved, read the action result before retrying
**h**: a failed refresh does not undo the save. Check for recovery
instructions if the interruption persists.

**Find a History action.** Press **:** inside History. Type a verb
(`restore`, `compare`, `pin`) or a case-sensitive shortcut. Use arrows
or the wheel to move. Hover previews the effect; a click focuses the
row. Enter while previewing restores keyboard focus. Enter on the
focused action invokes the normal shortcut, never an approval. Esc
returns to the same checkpoint. Options depend on the selected save
and run state. For example, `Apply` appears only for saved workspace
files in a Draft with exchange configured. **?** lists the same keys.

**Find a checkpoint.** Press **/**, type part of a label or checkpoint
ID and press **Enter**. Bay moves to the next match across all pages of
the current list, wrapping at the end. **n** repeats forward; **N** goes
backward. ASCII letters ignore case. Esc cancels. No match leaves the
selection in place. Search never opens files, decrypts messages or
starts a restore. Refresh with **R** to include new saves.

| History key | Retained points | `bay checkpoint list` option |
|---|---|---|
| **P** | Current protected point | `--protected` |
| **B** | Beginning of the current history, if retained | `--cause beginning` |
| **m** | Manual saves, regardless of label | `--cause manual` |
| **g** | Automatic events, including Stop (even explicitly requested) and matched Apply | `--automatic` |
| **I** | Pinned points, whether protected or not | `--pinned` |
| **1** | Workspace tree without a separate Host tree | `--scope workspace` |
| **2** | Host tree without a Workspace tree | `--scope host` |
| **3** | Both trees from the same save, even if different | `--scope paired` |
| **E** | Points referencing sealed inputs, even if no longer local | `--sealed` |

Repeat a key to show all. Filters replace each other. Protection can move after a matching Apply; Beginning never redirects to the new point. If Beginning expired, the CLI returns an empty list and the full-screen view explains why it returned to all points. **P** filters; lowercase **p** reviews changing a pin.

Use `history workspace`, `history host` or `history paired` in the plain
console. Scope matches the exact trees saved, not where you work now.
A paired checkpoint is not listed under either single-tree filter.
Conversation coverage is independent. For inherited points after a fork,
use `bay ancestry --scope paired --id recovered` (or `workspace` or `host`).
Use `bay checkpoint diff POINT --paired` to compare both sides before
extracting them; for inherited points substitute `ancestry` for `checkpoint`.

**What was saved most recently?** Next open reports conversation coverage from the newest retained index entry, not the protected checkpoint or the journal that will resume. Older indexes can say unknown. `bay checkpoint list --latest` reads only that entry's manifest and returns one list row with its event, label and coverage. A newer files-only save does not inherit an older conversation. A missing newest manifest or pending cleanup is an error, not a reason to substitute an older save. This shortcut does not check other manifests or file data; use `bay checkpoint verify --all` before relying on the history.

**Did files change since that save?** In **Next open** on a stopped
Bay, press **o** to compare the latest save with current workspace files.
This explicitly scans the project and displays paths. Press **x** to
inspect a changed file. Back returns to Next open. A changed index
requires a fresh preview. A Host-only latest save never falls back to
another checkpoint: use History and choose a workspace save. Neither
the journal nor the file comparison says which turn caused a change.

**Missing checkpoint output?** If stdout fails after a confirmed save,
Stop or Reset, read stderr for the committed result. Open
`bay -i --id UUID` and press **h** for History. When stopped, use
`bay checkpoint list --id UUID` rather than repeating a save: another
manual save can expire an older point even with the same label and files.
Stop can report `no new checkpoint` when configured not to capture.
If the conversation coverage warning says unavailable, check that exact
ID, not whichever point is newest now.

`bay checkpoint list --point POINT_ID --id UUID` returns just that
retained row. `origin` means the Beginning of the current history, not
necessarily the protected point. After Reset compare `history_id` and
`manifest_sha256` with your saved record. A missing or expired ID is an
error. This lookup and a session-only import don't need to read every
other manifest. Neither proves the remaining history is intact.
A Restore that replaces files also needs the retained manifests and
Undo trees for cleanup. If one is missing, Bay refuses that review
before importing the conversation. Use `--session-only` to recover just
the journal from an intact checkpoint.

**Did a particular checkpoint expire?** Save `history_id` and `id` from
the list together. When stopped or using a running or detached host terminal, run
`bay checkpoint lookup HISTORY_UUID POINT --id UUID`. The index reports
`retention: "retained"` or `"expired"` with the original sequence and
manifest digest, even after collection. An unknown ID is an error, not
evidence of expiry. Reset replaces the index: an old history UUID fails
rather than returning the new `origin`. Independent backups are separate.
This reads no manifest or file data. Even a damaged save can be marked
retained. Use `bay observe --checkpoint HISTORY_UUID POINT` to verify
the data and record the result, not `lookup`.

**Did that expired save include my conversation?** `recorded_session`
is `true` when the index recorded encrypted conversation data at capture,
`false` when it did not (including an incomplete capture), and `null`
when an older index has no coverage bit. This does not check a key or
open a journal. An expired save cannot be imported from that index.
Check independent backups or other retained session saves.

**Missing Restore output?** Restore and its Undo each create a separate
receipt when files change. If stdout fails after commit, stderr gives
the new receipt and exact Undo preview. If both streams were lost, check
`bay checkpoint receipts --id UUID` and verify the target before doing
anything else. Do not replay the confirmation. Reopen a replaced Live
folder first. No change means no new receipt.

**Check without stopping.** From the host, `bay checkpoint list --pinned`
shows which saves will survive rolling expiry. `--latest`, `--point`,
pages and filters work on a running or detached host-supervised terminal
as well as when stopped. These are saved manifests, not unsaved edits.
If the supervisor changes during a read, refresh and try again. After
a storage-budget refusal leaves an unfinished capture, use plain `list`
or a filter to inspect the committed history. Pages, exact reads and
pinning require settled history. A running list never finishes a failed Stop.
`bay checkpoint usage` can also report space and `cleanup_pending` while
the shell stays open. `lookup` needs settled history. Neither command
retries a failed Stop during a host-supervised run. If a capture holds the
history lock, wait and retry the read. A long verification or usage scan
can likewise cause a concurrent save to report busy.

**Find an Undo receipt without stopping.** `bay checkpoint receipts`
lists Restore records newest first, including on a running or detached
host terminal. Add `--exchange EXCHANGE_UUID` to look up an accepted
peer file locally. An empty result is not permission to repeat an import.
The receipt identifies the operation, not the health of its saved data.
Use `bay checkpoint verify --all` to check Undo data and stop before
previewing `bay restore --undo RECEIPT -n`.

**Check contents while you work.** `bay checkpoint verify POINT` and
`bay checkpoint verify --all` also work on a running or detached host
terminal. The latter includes retained Undo data. Both read saved bytes,
not unsaved edits. Encrypted conversations are checked as stored, without
opening a key. Stop first for decryption, ancestry, interrupted storage
recovery or a private-kernel guest. A full check holds a shared history
lock: avoid scheduling it across Stop or a planned save.

**Long histories.** `bay checkpoint list --limit 10` returns
`{retained, points, next}` newest first. Add one filter after the limit,
for example `bay checkpoint list --limit 10 --sessions`. Repeat it on each
call: `bay checkpoint list --limit 10 --sessions --cursor "$token"`.
The limit bounds the number of manifests inspected (1–100), not how many
match. `retained` counts all retained points. **An empty page can still
have a next page.** Stop only when `next` is null.

Each call reads the index and only that page’s manifests. It holds no
lock between calls. Changing the filter, saving, pinning or resetting can
invalidate a cursor. Discard the partial list and restart without a cursor.
Plain `list` without `--limit` still returns an array.

Use **Home** or **End** to select the newest or oldest matching checkpoint. Click a row to select it, or use the wheel over the list to move one point at a time. Moving the pointer alone never changes the recovery target. **?** lists History keys for the selected point. **Enter** opens details including exact Unix seconds; the list uses UTC. A saved conversation is evidence of storage, not a successful agent turn. Check the actual file changes and journal before repeating a request. After a file Restore, keep the printed receipt and use its `bay restore --undo RECEIPT -n` command, not the exchange Undo command. Reopen a replaced Live directory before continuing.


In History, **S** shows points with encrypted conversations; **!** shows recorded conversation capture failures. Repeat the same key to show all, or press **R** to refresh the active filter. An empty result returns to all points with a notice. The CLI equivalents are `bay checkpoint list --sessions` and `bay checkpoint list --session-issues`; each returns `[]` if empty. These read metadata, not message text. Files-only saves with no attempted capture aren't failures. A saved conversation still needs its key for recovery.

**Keep a checkpoint before Stop.** On a running or detached Process,
Container or gVisor Bay, select the saved point in History and press
**p**, or use the same `bay checkpoint pin POINT -n` and `--confirm`
commands from the host. This verifies the saved data and protects that
point from rolling expiry without stopping the shell, saving new work
or expiring another point. A new run, save or changed history invalidates
the review. If the reply is lost, refresh History and press **I** to
check the pins before trying again. Pins still count toward storage;
unpinning can expire other points and requires a stopped Bay.

In History, press **p** on a stopped Bay to review Pin or Unpin. Space advances through the expiring IDs, causes, coverage and labels. A `|` continues a label, not a new loss. Only lowercase **y** on the last page confirms. The review ID matches `bay checkpoint pin POINT -n` or `bay checkpoint unpin POINT -n`. Pinning keeps the point outside rolling retention; it still counts toward storage. Unpinning a protected checkpoint does not remove its protection. CLI previews include `expiring_details` keyed by checkpoint ID when a point would expire.

For a checkpoint with an encrypted conversation, History shows whether it is **rolling**, **pinned** or **protected**. Unpinning puts an unprotected point back in the queue. That can immediately expire a *different* conversation. Look for `+ encrypted session` beside each affected checkpoint ID. Cancel with **Esc** to pin the other point first.

Save and Stop reviews in `bay -i` warn how many encrypted sessions would expire by count. In JSON, `expiring_sessions` is the subset of **checkpoint IDs** containing conversations, not conversation UUIDs or message text. Look beside `expire` in Pin/Unpin previews and `expiring` in next-save estimates. An absent field means none identified by count, not a guarantee against additional byte-budget expiry. Automatic saves do not pause for this review.

To stop adding pins, set `allow_pinning = false` under `[checkpoints]` in the host defaults or workspace preferences, or `[settings.checkpoints]` in a profile. Review and adopt the change. Existing pins remain protected from rolling expiry and can still be released. By default pinning is allowed. Neither a label nor a pin is an independent backup.

**Change how often Bay saves.** With the Bay stopped, press **h → s → F**
in `bay -i` or use the CLI (required for signed settings). Choose `manual`,
`minimal`, `balanced` or `frequent`. Review `frequency.trigger_changes`
and `frequency.effective` before confirming. Explicit triggers and the
timer still win: `manual` does not turn off an explicit Stop save or
timer. Check `next_save` for points at risk from the next ordinary save.
For a microVM or full VM, set and approve `on_handoff = false` under
`[checkpoints]` before selecting Frequent. Open saves in those guests
apply to cold starts only, not reattachment.

```sh
bay checkpoint frequency frequent -n
bay checkpoint frequency frequent --confirm PLAN_ID
bay config explain checkpoints.frequency
```

This sets one workspace override without adopting pending defaults or
profiles. It does not create a checkpoint. Renew generation-bound routes
afterward. Check `bay migrate receipts` before retrying a lost reply.

**Schedule saves without changing events.** Stop a Process, Container
or gVisor workspace. In `bay -i`, press **h → s → M** or find
**Checkpoint timer** in History's action picker. Use the host CLI for
signed settings. Use whole minutes (1–525600) or `0` to turn off
the timer. The default is off. This changes only the workspace's
`checkpoints.interval_minutes`, not its preset or explicit triggers.

```sh
bay checkpoint interval 15 -n
bay checkpoint interval 15 --confirm PLAN_ID
bay config explain checkpoints.interval_minutes
bay checkpoint interval 0 -n
```

Review `interval.trigger_changes`, `interval.effective` and `next_save`
before confirming. Shorter intervals can retire older manual saves.
The clock starts with the supervisor and restarts after each timer
attempt or failed Stop. A manual or event save does not restart it:
a timed save can follow immediately. The timer requires a primary or
extra shell, including detached terminals. An empty Start doesn't save,
but the first terminal can find the timer already due. Disabling the
timer doesn't cancel event saves. Renew routes
after a change; find a lost reply in `bay migrate receipts`. A VM
cannot enable this host timer.

Inspect `bay terminals --id UUID` while running. `checkpoint_timer`
is separate from the `shutdown` countdown. `remaining_seconds` is null
when off or suspended, otherwise the time until the next attempt is
due, rounded up. If `suspended` is true, Stop cleanup failed. Check
History and follow `error` rather than waiting for another automatic save.
At zero with `terminal_present: false`, the timer waits for a terminal.
Zero does not mean a save succeeded. Pending clients, Stop or unavailable
custody can defer a due attempt. Check `error` and `bay checkpoint list`
for the result; unchanged content can skip a point. A failed automatic
Stop restarts the interval just like a failed explicit Stop.

**Keep this value even if the profile changes.** Suppose your profile
sets `retain = 3`. To keep three rolling points in just this Bay, stop
it and run `bay checkpoint retain 3 -n`. If `transition.override_only`
is true, the value stays the same but its source becomes `bay.toml`.
After review use `bay checkpoint retain 3 --confirm PLAN_ID`. The same
rule applies to `frequency` and `interval`, including a timer set to
`0`. A repeated local setting is refused. A source-only change advances
the generation and requires fresh route approvals, but saves and expires
nothing.

**Return one setting to its inherited value.** Use `inherit` instead
of a count, preset or interval. Unlike setting the same value yourself,
this removes the override from `bay.toml`. Changes to the supplying
layer can then appear as future proposals. In History, type `inherit`
at the retention or timer prompt. For a local preset, press **F** and
choose **Inherit**. Hover or use the arrow keys to see what changes.
Click or Enter opens the review; only **Y** on the last page confirms.

```sh
bay checkpoint retain inherit -n
bay checkpoint retain inherit --confirm PLAN_ID
bay checkpoint interval inherit -n
bay checkpoint frequency inherit -n
```

Check `transition.inherited_from`, the previous and new value,
`effective_retain`, `effective_interval_minutes` and `next_save` before
approval. Bay uses approved profile revisions, not
newer channel heads. If defaults or workspace edits are pending or the
approved sources cannot be reconstructed, resolve them first. A change
of source alone still advances the settings generation. No history
expires just by removing an override. Reapprove affected routes.

**Keep newest N or keep all.** Stop the Bay. Press **h → s → T** in
`bay -i`, or use the host CLI (required for signed settings). Enter a
positive count or `all`. This changes only this Bay’s `checkpoints.retain`
override. Protected and pinned points do not count. The change removes
nothing immediately. Review `next_save.expiring` before confirming:
these are the IDs that the next ordinary save would retire by count.
A separate byte budget still applies even with `all`. Pin anything you
need first and get a new review.

```sh
bay checkpoint retain 5 -n
bay checkpoint retain 5 --confirm PLAN_ID
bay checkpoint retain all -n
```

Review pending local edits first. This command does not adopt other
profile or default changes. It advances the settings generation, so
renew generation-bound routes. If interrupted, inspect `bay config
explain checkpoints.retain` and `bay migrate receipts` before retrying.
Use **Z** only to start new history, not to adjust the rolling count.

Press **s** for Storage, or run `bay checkpoint usage`. `session_points` counts checkpoints with encrypted conversations, not distinct conversations or verified backups. Logical bytes include both components of paired saves and any saved conversation. Charged bytes count retained manifests and unique encoded objects. Undo-only bytes count extra recovery manifests and objects outside that budget. Allocated bytes use filesystem blocks for the history directory, index, manifests and objects, not the working copies, runtime disks or external backups. Shared filesystem blocks may not be reclaimed on deletion. Available bytes and inodes describe the filesystem, not a reservation.

In **History → Storage** on a stopped Bay, press **L** to review a budget or **Z** to review replacing the entire history. Neither key alone deletes anything. Both open the same reviews as the History shortcuts, including any losses outside the current filter. **Esc** returns. If a writer holds History, wait for it to finish and retry **s**.

**Protected + pinned minimum** (`protected_and_pinned_bytes`) is the smallest retention budget that fits the current protected point and all pins. Shared chunks count once. A budget that tight may expire every rolling point and leave no room for another save. Preview it first. Undo does not count against this budget, but it can keep objects on disk after the last checkpoint referencing them expires.

If Bay refuses a save, **need at least** includes the new point as well as the protected and pinned data that must survive. The protected and pinned number is part of that total, not an extra charge. In History, press **s** to see the current minimum or **L** to review a new limit. Raising the retention budget does not create free disk space.

**What did deduplication and compression save?** In History press
**s → D**, or inspect `savings` in `bay checkpoint usage`. Start with
`logical_bytes`, subtract `deduplication_bytes` for repeated content,
subtract `compression_bytes` for smaller encoded payloads, then add
`frame_header_bytes`. That gives `encoded_object_bytes`. Adding retained
manifests gives the retention charge. The figures use the stored layouts,
not today’s settings. A packed file may contain multiple frames. Both
sides of paired points and encrypted session bytes count; Undo-only
objects do not. This is an accounting estimate from manifest lengths
and object sizes, not a verification or a measure of filesystem free
space. If `savings` is null, verify history before relying on the figures.

**Stop refused because the checkpoint budget is too small?** Leave the shell running. On a running or detached Process, OCI or gVisor Bay, press **h → s → L** or preview `bay checkpoint budget 10GiB -n --id UUID`. Check `previous_limit` and `max_storage` in bytes. Choose a larger limit that fits the requested save or `unlimited`. Confirm the same value with `bay checkpoint budget 10GiB --confirm PLAN_ID --id UUID`. `applied: true` means the controller raised the ceiling. This does not expire anything, save files, retry a failed Stop or guarantee that a later save will fit. Check Storage if the reply is lost. Repeat the original Stop command separately. If you used `bay stop UUID --checkpoint`, keep `--checkpoint`: under Manual, plain Stop does not save. A changed history, different controller or transfer hold invalidates the operation. Stop first to reduce the limit or set one on an unlimited Bay. This route does not operate on VM guests.

**Rolling only** (`rolling_only_bytes`) estimates the encoded data held exclusively by all rolling checkpoints together. A shared chunk counts once, and never if protected, pinned or needed by Undo. This is not a promise of free space or the result of deleting one point. Viewing it changes nothing.

**Reuse by file or by chunk.** Set `deduplication = "file"` in `[checkpoints]` or a profile's `[settings.checkpoints]` to store each large file in one object. Unchanged copies share that object. Editing one byte can cost another entire file. The default `"chunked"` reuses unchanged portions across different files and versions. Files up to 1 MiB already fit in one object. Both settings keep bounded verification and use the same logical tree identity. Check `bay config explain checkpoints.deduplication` before adopting a change. It affects new captures, including Undo, not old data or encrypted conversations. Allow space for both layouts while old points or receipts survive. Upgrade every reader before switching: a file-mode capture or Undo advances the history reader requirement to version 6. Switching back does not downgrade it.

**Trade disk space for less compression work.** Set `compression = "off"` in `[checkpoints]` of the workspace or host defaults, or `[settings.checkpoints]` of a profile. Check `bay config explain checkpoints.compression`, then review and adopt the change. The default `"auto"` uses Zstandard only when it saves space and skips common precompressed formats. `"off"` stores **new** file chunks raw, including host captures and Restore Undo. Existing chunks keep their encoding and are still shared. Changing back does not repack them. A raw save can hit the storage budget sooner. Neither choice disables conversation encryption or compresses ciphertext.

On a stopped workspace, use `bay checkpoint budget 10GiB -n`. Review `previous_limit` and `usage.max_storage` in bytes (`null` means unlimited), projected `usage.charged_bytes` and every ID in `usage.expiring`. Confirm with `bay checkpoint budget 10GiB --confirm PLAN_ID`. A changed budget or history invalidates the approval even when the expiry list stays empty. Set a positive whole number of bytes, `MiB`, `GiB`, `TiB` or `unlimited`. This does not change the rolling count, reserve free space or cap the working tree. Protected and pinned points count toward the budget but never expire to fit it.

In this budget preview, `usage.expiring_sessions` lists the checkpoint IDs with conversations that would be removed to fit the proposed byte limit. It is omitted if empty. `usage.session_points` is the number **left after** that change. If it drops to zero, cancel and pin the conversation you need, then preview the budget again. This affects saved recovery copies, not the live journal.

When points expire, `usage.retiring_charge_bytes` is how much the
**retention charge** will drop. It includes objects still needed by Undo.
`usage.retained_by_undo_bytes` is the part still needed by one or more
Undo receipts, counted once per distinct encoded object. Subtract it
from the removed charge to estimate how many encoded bytes lose their
last reference. History shows this as **Unreferenced**. For example,
removing 10 MiB of charge when Undo still needs 8 MiB leaves 2 MiB
unreferenced, not 10 MiB of free disk space.
On confirmation, both fields and `allocation_change_bytes`
are at the top level. The last number measures history blocks after
cleanup minus before publication. Negative means smaller; missing means
not measured, not zero. In History, press Enter for the full result.
Neither number is free space returned to the filesystem. Reflinks, Undo
and filesystem allocation can make the numbers differ. If cleanup is
pending, the budget decision is already committed. Check `bay checkpoint
usage` before doing anything else; do not repeat the confirmation.

In stopped History press **L** to enter a checkpoint limit or `unlimited`. Enter previews; Space pages through every loss. Only uppercase **Y** on the final page applies the limit. Review the checkpoint ID, cause, label, coverage and encrypted session warning. The CLI exposes the same details in `usage.expiring_details`, keyed by each ID in `usage.expiring` (oldest rolling admission first). Neither the active project nor Undo receipts are deleted to meet this limit. Raising it later cannot bring an expired checkpoint back.

**Review a manual save without stopping.** `bay checkpoint -n` or
`bay checkpoint --label "before refactor" --dry-run` previews the same
retention losses and storage warnings as Stop. This reads private labels.
Repeat with `--confirm PLAN` instead of the preview flag to accept that
warning and save. Omit `--notify` and `--save-anyway` in this flow.
The label, approved settings, retention queue, low-space warning and
active host run must still match. It saves files as they are at confirmation,
not preview time. Use `bay checkpoint create` when you need to approve
specific file contents instead. Plain `bay checkpoint` still saves directly.

For `bay checkpoint` and `bay checkpoint --label TEXT`, below 256 MiB free or 256 available inodes Bay asks **Save anyway?** (default No). Without a terminal use `bay checkpoint --save-anyway --label TEXT` only after reviewing available space. This accepts the warning, not a storage guarantee. Bay rechecks each history write against a 1 MiB reserve and requires at least four available inodes where reported. If a save fails, free space locally and retry. These warnings concern the host history store, not free space inside a guest.

The answer applies to the reviewed settings and retention queue. If another client saves a point or changes the budget while you decide, inspect History and try again. This is a save of the current files, not a freeze at prompt time. For a stopped, content-bound review use `bay checkpoint create --scope workspace -n`.

**Which write should I undo?** In History press **U**, or type
`history receipts` in the plain console, to see the latest 20 Restore
receipts, newest first. You can inspect these on a running or detached
host terminal too. Stop before previewing Undo. These include
selected restores, Trial and peer imports, and Undo itself. Peer entries
show the exchange UUID, not a filename or payload. Run a displayed
`bay restore --undo … -n` preview on the host to check the exact effect
and whether it still applies. The viewer never executes it. Use
`bay checkpoint receipts` for older records, or **e** in the library
for Apply and Absorb receipts instead.

After a whole-project or path Restore or Undo, the History result line
shows the exact receipt UUID. Compare that ID with the one in the Undo
preview: another write can change which receipt is newest. In Live,
reopen the host folder even if you restored only one file.

Press **r** to preview restoring the selected point, or **u** to review reversing the latest restore receipt, independent of the selected row. Both require a stopped workspace. Read the target: Live replaces the original host folder; Draft replaces only its private project. Stop external writers before a Live restore and reopen the folder afterward. For a paired point, Restore uses the workspace component. Space advances through changed paths. A `|` in the left margin continues a long name from the previous line or page. Only uppercase **Y** on the final page confirms. Resize or another key cancels. Use the CLI for older receipts. Changes after review can invalidate the operation.

**Recover a file or directory.** Run `bay restore POINT --path src/parser.rs -n`, review `added`, `removed` and `modified`, then repeat with `--confirm PLAN_ID` instead of `-n`. Use a project-relative path, not a glob. The selected subtree becomes an exact copy: later additions inside it disappear, including a selected file absent from the checkpoint. A missing parent, a hard link crossing the selection or included Git administration data blocks the operation. Select a wider safe parent or extract elsewhere. Other entries, including the current Git index, retain their contents. Bay still stages and exchanges the entire directory, so allow space for a full copy, stop external writers and reopen Live folders afterward. Changes anywhere in the project invalidate review. Undo uses the same restore receipt as whole-project recovery.

In `bay -i` open History with **h**, highlight a checkpoint, press **t**, and type a project-relative path. Empty input or Escape cancels. Enter previews the same plan as `restore --path`; check the destination and removals before confirming with uppercase **Y** on the final page. If the path or review does not fit, use the CLI. **r** still restores the entire project.

**Live Git safety.** Whole-project Restore, Undo and Everything
(`--include-session`) refuse changes inside any `.git` directory,
including nested repositories, indexes, hooks, configuration, modes,
timestamps and linked file contents. Adding or removing the directory
also counts. Bay refuses `.git` files pointing elsewhere and in-place
recovery of a Live root inside Git administration. Stopping writers
and confirming a plan are not approval to change host Git settings.

For an ordinary file use `bay restore POINT --path src/parser.rs -n`.
For a private review use `bay checkpoint extract POINT --out NEW_DIRECTORY`
or `bay checkpoint extract RECEIPT_ID --out NEW_DIRECTORY --receipt`
for an Undo preimage. Use an absolute path under a private directory
outside the project. Inspect as untrusted data, not with Git, project
scripts or an editor that loads project settings. Conversation-only
recovery does not restore files. A private Draft is not a Live target.

**Inspect before replacing.** During **r**, **t** or **u**, press **x**
and enter one listed project-relative file. `-` is current text, `+` is
the proposed replacement. Use a private terminal: this can show sensitive
text. Each side is limited to 64 KiB; links and Git administration files
are excluded. Inspection ends the review without writing. Start a fresh
review to confirm. Even an unrelated edit invalidates the preview.

The same file inspection is available in JSON from a host terminal:

```sh
bay restore origin -n --text src/parser.rs
bay restore origin --path src -n --text src/parser.rs
bay restore --undo "$receipt" -n --text src/parser.rs
```

`diff_path` and `diff` appear only on explicit inspection. `--text`
does **not** narrow the operation: the first command still previews the
whole project, the second the whole `src` directory, and the third the
entire reversal. Check `changes` and `target` before using `--confirm`
without `-n --text FILE`. The plan ID covers the full reviewed scope.
For a filename starting with a dash, use `--text=-name`.

To reverse a restore, find its ID with `bay checkpoint receipts`. Run `bay restore --undo RECEIPT -n` to see the original operation, destination and exact path changes. Replace `-n` with `--confirm PLAN_ID` only after checking those changes. Undo refuses to overwrite newer edits anywhere in the tree. `bay undo` is separate: it reverses Apply or Absorb.

When the approved policy saves before Restore, Bay stages the current tree before changing files. The new `restore` checkpoint and its Undo receipt appear together after the exchange is verified. With `retain = 1`, this keeps the work just replaced, not an older rolling point you restored from. Pin the older point first if you need both. This also applies to path restore and Undo. If the new save cannot fit, the restore stops without expiring the selected point. No temporary user pin is needed.

Check `before_save` in the `-n` output. `null` means no automatic save, including when the trees already match. Otherwise `expiring` lists checkpoint IDs that would leave the rolling history by count. A `byte_budget` can expire additional points once the actual size is known. History shows these IDs before the file changes. A change to the rolling order, pins, protected point or budget invalidates an outstanding save review. Preview again before confirming.

**Browse without restoring.** Stop the Bay first. In History press **w** for saved workspace files or **W** for the saved host side. The first 256 entries include the root, modes, file lengths and escaped names, never link targets or contents.

**Read one file in a private terminal.** Press **x** for workspace text or **X** for host text. Type its original relative path and press Enter to reveal the saved version, or Esc to cancel. Each numbered line escapes control characters, including a trailing `\n` if present. Contents may be recorded by your terminal. Outside the console:

```sh
bay checkpoint browse POINT
bay checkpoint browse POINT --host
bay checkpoint browse POINT --text src/main.rs
```

Bay verifies the checkpoint before displaying it. No fallback to current files. `--text` can reveal private data in scrollback; it prints one escaped line for an independent UTF-8 file up to 64 KiB without NUL. Use the original project-relative path, not the escaped display spelling. Links and Git administration files are excluded from text inspection. Add `--host` to read only the saved host side. Neither view decrypts conversations or extracts files.

**Did the last reply finish?** On a stopped Bay, `bay checkpoint browse POINT --conversation` or History → **J** explicitly authenticates one saved managed OMP or Pi conversation without starting Restore. It shows package sizes, versions and the recorded stop reason on the journal's last branch, not prompts, replies or error text. Even `stop` is a journal claim, not proof of completion. No current transcript is needed, nothing is imported and no request is retried. Use **D** separately to check file changes.

If the Bay now opens a shell or uses a different adapter or folder, supply the original context: `bay checkpoint browse origin --conversation --adapter pi --cwd project:/ --id UUID`. Both flags are required together and must authenticate against the saved package.

**Inspect before importing.** `--key` selects an explicit conversation
key, including an earlier generation. A wrong key fails even if Bay has
the right one locally. The workspace backup key is not a substitute.
On a fork, `ancestry browse` reads the source checkpoint and uses the
archived entry unless you specify its original adapter and folder.

```sh
bay checkpoint browse POINT --conversation --key "$keys/previous"
bay ancestry browse POINT --conversation --id recovered --key "$keys/session"
```

Neither command selects a conversation or prepares an import. On the
original machine you can omit `--key` for a managed save if the source
key still matches. An externally encrypted save always needs its own key.
On Live, explicit key paths require the approved original folder to be
available and locked. A managed-key preview without `--key` still works
if the original is gone.

**Compare before recovering.** In History press **d** on a paired point to compare its saved host with its saved Draft. This is read-only, including when you press **Y**. A changed `.` denotes root metadata. Paths include Git administrative files, unlike an Apply review.

```sh
bay checkpoint changes POINT        # saved workspace -> current workspace
bay checkpoint diff POINT           # current workspace -> saved workspace
bay checkpoint diff POINT --parent  # previous saved workspace -> selected saved workspace
bay checkpoint diff POINT --parent --host  # previous saved host -> selected saved host
bay checkpoint diff POINT --paired  # saved host -> saved Draft
bay checkpoint diff A B             # saved workspace A -> saved workspace B
bay checkpoint diff A B --host      # saved host A -> saved host B
```

**Just one file or directory?** Append `--path src/` or `--path src/main.rs`
to any comparison above or to `bay ancestry diff`. Use the exact project-relative
spelling in either inventory. Use `--path=--id` for a literal filename that
looks like an option. A trailing slash requires a directory on at least
one side. Bay includes that entry and its descendants, not `src-old` or paths
reached through a symlink. A missing selection on both sides is an error.
`file_scope` identifies the filter on `added`, `removed` and `modified` only.
Digests, logical bytes and sealed revision changes still describe the whole
comparison. An empty list does **not** mean the whole project is unchanged.

`scope_details` describes the selected entry itself, not a subtree total.
`before` or `after` is null when absent. Compare the kind, octal mode and
logical bytes (files and hardlinks only). `content_changed` compares file
bytes when both sides have them; `mtime_changed` compares timestamps when
both entries exist. Null means not applicable, not unchanged. A write
through a hardlink is visible even with a preserved timestamp. No link
targets or file contents are printed.

**Inspect the actual edit in a private terminal.** Replace `--path PATH`
with `--text FILE` to request a bounded, escaped `diff` in the same JSON:

```sh
bay checkpoint changes origin --text src/main.rs
bay checkpoint diff POINT --parent --text src/main.rs
bay ancestry diff POINT --paired --text src/main.rs
```

This can expose private text on **either side**, including a removed file.
A leading `-` requires the `=` form, for example `--text=--id`. Each present side must
be an independent regular file outside Git administration, at most 64 KiB.
There is no viewer or temporary extraction. Binary, NUL-containing and
non-UTF-8 changes show byte spans instead of payloads. The preview shows
one replacement span, not a patch; long text is truncated and marked.
Current bytes come from the same stopped scan as the reported inventory.
Only the explicit `--text` form prints file content on the CLI.

In History, open **o** (current), **d** (paired), **D** (parent) or **h**
(Host parent). Inside a comparison with changed paths, press **x** and
enter one changed filename after reading the privacy warning. Bay checks
both trees again before showing the diff. If another file changed on either
side, reopen the comparison. `|` starts a line, `>` marks a wrapped
continuation, and `*` marks a search hit. **Esc** returns to History.
No approval or Restore is available from the comparison.

Only `changes POINT` and `diff POINT` scan the current workspace. Both
require stopped, settled custody. Neither finishes an interrupted save,
clears a hold or repairs a Restore. Complete the pending operation first.
Saved-only comparisons require a stopped Bay but not its current original
folder; pass `--id UUID` from elsewhere. An interrupted capture blocks
inspection without running cleanup. A missing host component is an error,
never a request to read the current host instead.

**Which sealed inputs did I record?** Workspace-to-workspace comparisons
(`A B` or `POINT --parent`) show `sealed_refs_added` and
`sealed_refs_removed` only when the selections differ. History → **D**
labels them `SEALED REF +` and `SEALED REF -`. A minus means the next
checkpoint did not name that revision, not that a file was deleted or
access revoked. The comparison needs no key or local ciphertext. Host,
paired-side and current-file comparisons show file changes only.

**What changed between saves?** In History press **D** (uppercase) for the same comparison as `--parent`. Bay verifies both saved points, even when a filter hides the parent. Additions and removals run from the immediate parent to the selected checkpoint, including ignored files and Git metadata. This does not identify the writer or prove what a particular agent turn did. Beginning has no parent. If the parent expired or either point is host-only, choose two retained workspace IDs explicitly. Bay never silently skips a missing save.

**Did work survive an interrupted turn?** Stop the Bay and other writers.
In History select a workspace save from before the turn and press **o**
(**Changes since save**), or run `bay checkpoint changes POINT`. A new file
is **added** here but **removed** in `bay checkpoint diff POINT`, which
shows the reverse direction for recovery. This reads the current Draft
copy or Live original, including ignored files and Git metadata. The
manifest identifies the starting save; `logical_bytes` describes current
files. By default no contents, conversation or home files are shown. A Host-only
save has no workspace to compare. A missing Live folder, active writer
lease or pending recovery prevents this scan. The comparison is not a
checkpoint or proof that a particular turn made any change.

**What changed on the host between saves?** Within History press **h**
(**Host parent**) on a Host or Paired checkpoint. This compares the
saved Host tree of the immediate parent to the selected saved Host tree.
No current host folder is needed. If either side lacks Host coverage
or the parent expired, choose two retained IDs explicitly with `--host`.
After a fork use `bay ancestry diff POINT --parent --host --id recovered`.

### Encrypted conversation checkpoints

**What does a normal save include?** `bay checkpoint`, normal Stop and enabled automatic saves now look for the current saved conversation when the approved entry is host-managed OMP or Pi. The project includes Git metadata and ignored files. The private component includes one native journal with its branches, supported attachments, OMP change history and the optional private file `/home/dev/private-note` in the Bay. It never scans arbitrary notes, account stores, the rest of the private home or your host home. Text and files can themselves contain secrets. Only the conversation component is encrypted.

A new Bay, an empty session without a saved turn, a host-only capture or a shell entry has no selected conversation to save. Starting OMP manually inside a shell does not turn on the OMP adapter. Emergency Stop skips new checkpoints.

A guest checkpoint warning is separate from the Stop result. An Open
warning may appear only after you leave the terminal. If the guest
capture itself fails, inspect Next open before retrying: a retained
disk may need repair. After reopening to repair it, repeat
`bay stop --checkpoint` if you wanted an explicit save.

**Portable microVM Drafts (experimental).** Stop first. Once the guest’s cold project and home are back, a normal checkpoint uses the guest’s verified OMP or Pi ID, never an old host selection. An idle reservation without a saved turn is not a conversation. An unsupported or incomplete record can leave a files-only save. Check `bay checkpoint list` and `bay checkpoint verify POINT --include-session`. Use `bay restore POINT --session-only -n` to preview a separate import without switching what reopens. A new-Bay conversation fork requires a host-managed barrier. Keep a complete cold backup for the rest of the guest home.

```toml
[checkpoints]
include_session = true       # false: ordinary checkpoints save project files only
include_attachments = true   # false: replace supported media blocks with text
include_private_notes = true # false: omit private-note
encrypt_session = true       # no plaintext session mode
```

Set these in the host-owned workspace preferences or defaults, or under `[settings.checkpoints]` in a profile. Review and adopt settings before use. An unsupported media layout, incomplete journal, oversized snapshot, inaccessible key or insufficient checkpoint budget can leave a **files-only** save. Check `session_issue` in `bay checkpoint list` or the warning in History. `session: true` means an encrypted component exists, not that you still have its key. A failed explicit session request or destructive reset does not silently downgrade.

**Would removing a local override start saving private notes?** Run
`bay config explain checkpoints.include_private_notes`. Compare
`session_effects.active`, `candidate` and `without_override`. The same
preview works for `include_session`, `include_attachments` and
`encrypt_session` under `checkpoints`. With ordinary conversation
capture off, the effective note and attachment flags stay false even
when their individual settings are true. An invalid fallback, such as
enabling capture without encryption, shows an error. `capture_if_selected`
describes the configured entry and policy only. It does not open the
journal, verify a key or promise that a conversation will be saved.

**Space as you keep talking.** The timer detects conversation changes without project edits. Identical consecutive managed snapshots reuse the same ciphertext. For packages of at least 128 KiB, Bay groups short native records and separates large notes, attachments and journal entries. It can reuse unchanged encrypted blocks from the previous compatible snapshot, not across Bays. Each point authenticates its entire sequence and holds its own references: expiring the prior point does not break recovery. This reveals repeated blocks and approximate sizes within the same history. There is no shared plaintext index. Older readers may not understand the new format; keep a verified backup and a compatible reader.

**Back up the key separately.** Bay creates a private key on first managed capture at `$BAY_HOME/session-keys/UUID/key`, outside the project and portable archive. Stop the Bay. Choose a new absolute path in a private directory outside Bay storage and all project trees. Keep it separate from the archive and archive key. Losing both the local key and its recovery copy makes these encrypted conversations unrecoverable. An exported copy can read any matching point, including older ones.

The registry filesystem must have a single mount view and support Linux read leases. If custody is unavailable, a normal save can report `session_issue: "key"` even when there is plenty of space. Check the registry mount, ownership and permissions. Do not delete or recreate a damaged key directory to clear the warning. Test a separately saved key against the point before making further changes.

Use a fresh preview for every export or recovery. A change to the destination directory can invalidate the review. Bay retires the confirmation before publishing the key, so even an interrupted attempt may need a new preview. Moving away an export or losing the recovered key again does not make the old confirmation usable.

Bay records a private key identity outside the workspace. A different key of the right size is not a replacement: automatic capture reports `key` and keeps the file checkpoint. The identity is not a backup.

**Upgrading an older registry?** Pin the last managed checkpoint first. Save a conversation with its adapter and working directory or export the key to authenticate it. Even on a shell-only branch you can add `--adapter pi --cwd project:/` (substitute the original tool and directory) to both export commands. The preview names the authenticated session context. Only confirmation records the key identity. Without a local identity or retained conversation, Bay cannot authenticate an old key and will not silently adopt it.

Key export and ordinary registry recovery publish from an anonymous
file. The destination filesystem must support Linux `O_TMPFILE` and
linking that file into place. If unsupported, choose another private
backup location or use `--key` for matching saved conversations.

**Encrypted registry recovery:** gocryptfs lacks anonymous files.
Only a verified `.bay-vault` mount uses `staging: encrypted-vault`:
a private `key.recover` file inside encrypted custody. It is readable
by the host owner while unlocked. If interrupted, preview again with
the same backup. `resume: true` means the staged bytes match a prefix
of the authenticated key. Confirmation reuses a complete stage or
recreates an incomplete one. Conflicting data blocks recovery. Neither
path overwrites an installed key. Verify a saved point after recovery.
Keep your backup even after successful verification.

**First save reports a key issue?** The checkpoint may contain files
without the conversation. Check `bay checkpoint list`. If the first
key was published but its storage could not be synchronized, leave the
key and its generation proof alone. After resolving the storage issue,
save again and verify the **new** point with `--include-session`. This
does not add a conversation to the earlier checkpoint.
Before publication, an interrupted save may leave a private
`session-keys/.initial-UUID` directory. Keep it private like the key
itself. Bay resumes a complete staged key only if its generation proof
matches. It refuses partial or conflicting key bytes and unexpected
entries instead of replacing them. Preserve the directory for recovery
if a new save still reports a key issue.

**If the local key is missing**, stop the Bay and pin a surviving managed checkpoint before more saves can expire it. Restore local custody from the separately exported key:

```sh
bay checkpoint key recover --from "$keys/recovery" -n
bay checkpoint key recover --from "$keys/recovery" --confirm PLAN_ID
bay checkpoint verify POINT --include-session
```

Before the first rotation, recovery authenticates the newest retained managed conversation with the configured adapter and directory, skipping externally keyed points. It needs neither the live transcript nor its attachments. If **no managed point remains**, a matching local key identity is sufficient: omit adapter flags and look for `proof: local-key-identity`. After rotation, omit adapter flags to use `proof: committed-rotation` even if all retained conversations still use earlier keys. This restores future capture, not expired conversations. If neither proof survives, Bay refuses recovery. A wrong key, changed input, unreadable history or existing local key also blocks installation. No files or selections are restored, and prior files-only saves stay files-only. For a one-time restore, use `--key` instead of installing a local copy.

If you changed entry tools or opened a checkpoint as a new shell Bay, add the original `--adapter pi --cwd project:/` (or `omp` and the original project subdirectory) to both recovery commands and to verification. The preview names the authenticated tool and directory. These options do not change what starts when you enter the Bay. A new Bay has its **own** key: export it separately. Its parent’s key cannot recover it.

```sh
bay checkpoint key --out "$keys/recovery" -n
bay checkpoint key --out "$keys/recovery" --confirm PLAN_ID
bay checkpoint verify POINT --key "$keys/recovery"
bay checkpoint verify POINT --include-session   # use the local managed key
bay restore POINT --session-only -n
bay restore POINT --include-session -n
bay restore POINT --new-bay experiment -n
```

In `bay -i`, press **h**, select a conversation point and press **r**. **Workspace only** is selected first, matching plain `bay restore`. Hover or move with the arrows or `j`/`k` to compare **Everything**, **Conversation only** and **Open as a new Bay**. Click or press Enter to start review. Only uppercase **Y** on the last page confirms. On the CLI substitute `--confirm PLAN_ID` for `-n`.

A new Bay gets a private Draft, the source barrier, shell startup, network off, a fresh UUID and a new protected Beginning. Only the project and imported conversation travel, not home settings, installed agent tools or access grants. The new ID is selected only there. Review and configure the native entry before launching it. Use the original adapter and directory hints below to verify the new Beginning while its entry is a shell.

Private notes are restored as `/home/dev/.bay/recovered-notes/NEW_ID`; the current `private-note` is never overwritten. `private_note_bytes` in the inventory marks a note-bearing snapshot (adapter version 5). Use `--key` on the CLI for separately keyed points. For a mixed history, `bay checkpoint verify --all --include-session --key "$keys/session"` uses the local managed key for automatic points and the supplied key for explicit ones. Without `--include-session`, `--key` tests only the supplied key, even if a local copy exists.

**Rotate the key for future conversations.** Stop the Bay. Export the current managed key to a private absolute path as shown above. Keep that recovery copy. Generate a **fresh** key, not an archive key or a password. Never place either file inside a project, tracked profile or Bay storage.

```sh
bay checkpoint verify OLD_POINT --key "$keys/recovery"
bay keygen "$keys/next"
bay checkpoint key rotate --previous "$keys/recovery" --next "$keys/next" -n
bay checkpoint key rotate --previous "$keys/recovery" --next "$keys/next" --confirm PLAN_ID
bay checkpoint
bay checkpoint verify NEW_POINT --key "$keys/next"
```

Use the new point ID only if that checkpoint includes a conversation. **Rotation does not rewrite or revoke older copies.** Verify or restore earlier points with their original `--key`. Keep each generation separately labeled for the points, forks and archives it protects. A fork's `checkpoint key --ancestry` export must authenticate against its archived managed conversation; it cannot simply export a parent's replacement key. Changing a conversation key does not rotate a backup archive key (`bay rekey`).

If interrupted, run the same rotation with `-n` again, not a saved approval. `resume: true` requires both original backups in the same order. `already_installed` means only finalization remains; `recover_missing` means Bay will reinstall the replacement from its backup. Until completion, implicit key use is blocked. Explicit recovery copies remain usable. If the change already committed, check the current key before attempting another rotation.

**Parallel checks and imports.** On a stopped Bay, file and managed conversation checks can share the same settled workspace. They need no Live source lock. Pending recovery requires exclusive workspace access. Separate stopped Bays can import their own managed conversations (`restore POINT --session-only`) concurrently. Each import or external-key check locks its workspace and any Live source exclusively. File restoration, forks, ancestor imports and imports using `--key` need exclusive registry access.

A refusal tagged `[registry_busy]`, `[workspace_busy]`, `[history_busy]`, `[source_busy]` or `[profiles_busy]` is not an integrity verdict. `[retry=read]` means wait for the other operation, then verify again. `[retry=review]` means check that Bay's actual journals, selection and import result before previewing again. Never replay a batch blindly.

The same contention tags apply to `checkpoint verify POINT` and `checkpoint verify --all` without conversation flags. Neither requires a conversation key. `--all` also checks undo receipts; success for a single point does not cover the rest of history.

**Test the recovery key before relying on it.** On a stopped Bay, add `--key` to verify the saved conversation, not just its encrypted bytes. Bay authenticates the original workspace, adapter and working directory, then checks the transcript and attachments in memory. It reports only the current and source workspace UUIDs and the counts of verified points and sessions. It does not import, select or launch anything.

```sh
bay checkpoint verify POINT --key "$keys/session"
bay checkpoint verify --all --key "$keys/session"
bay checkpoint verify --all --key "$keys/session" --ancestry --id recovered
```

`--all` checks the entire chosen history, including Restore Undo data. At least one session must exist, and **every** saved session must open with its assigned key and adapter context. A failed check gives no partial success report. `--ancestry` checks the fork’s source history instead of its current saves. None of these checks verifies an independent backup.

For a single checkpoint, choose either `--include-session` for local
custody or `--key FILE` for an explicit key. Combining them is only
valid for `--all` with both kinds of conversation.

**Changed harnesses or working directories?** Give the original context
for each exception to the current entry. For example, after moving from Pi
at the root to OMP in `backend`:

```sh
bay checkpoint verify --all --include-session \
  --adapter omp --cwd project:/backend \
  --point-context "$earlier=pi:project:/"
```

Repeat `--point-context` for each exception. With a shell entry, map
every saved conversation or supply a default `--adapter` and `--cwd`
for those left unmapped. Each assignment must match one retained
conversation. Duplicate, unmatched and unused explicit defaults fail.
Bay never guesses a different adapter, directory or key. Context hints
can be combined with the recovery key assignments below. Verification
does not change the active entry or select a different conversation.

**Several generations, same adapter and directory?** Use the exact checkpoint IDs from the chosen history. Assign each older conversation its own key, repeating the file if necessary:

```sh
bay checkpoint verify --all --key "$keys/current" \
  --point-key "$first=$keys/old" --point-key "$second=$keys/old"
```

Add `--ancestry --id recovered` to check an offline fork's source. Bay uses the default file only for unassigned points. It never tries another key after a failure. Each assignment must match one retained conversation; duplicate IDs, unused assignments and an unused default fail the entire check. No key is installed and the report contains counts, not file paths.

**No default key?** Assign every retained conversation explicitly. This
also works with `--point-context` after changing adapters. On the original
host, use `--include-session` instead of a default file to check unassigned
managed conversations with the local key. An external conversation never
uses the local key. Do not combine point keys with `--managed-key` or with
both defaults together.

```sh
bay checkpoint verify --all --point-key "$first=$keys/old" --point-key "$second=$keys/new"
bay checkpoint verify --all --include-session --point-key "$first=$keys/old"
```

**Check mixed custody away from the original host.** If some sessions used automatic capture and others used one explicit key, check both separately backed-up keys in one pass without installing either:

```sh
bay checkpoint verify --all --include-session --key "$keys/explicit" --managed-key "$keys/exported"
```

Use the recovery copy from `bay checkpoint key --out` for `--managed-key`. An explicit managed copy never falls back to the local key. Both kinds of session must be present and authenticate; no partial report is printed. Omit `--managed-key` to use local managed custody instead. For a single kind use `--key` alone with the matching recovery copy. Verification does not restore any conversations.

New session saves use a separate object namespace: identical project bytes cannot substitute for a missing encrypted component. Older session points remain readable at their original addresses. Once a new session point is saved, earlier builds cannot manage that history. Keep a verified pre-upgrade export and the matching installation; never downgrade in place.

**Require a specific external key instead.** Stop the Bay. On host-managed
barriers, use `bay entry status` to check the native OMP or Pi selection
and `bay entry select UUID` to change it. For a microVM, finish a native
turn and run `bay stop` first. Check `session.id` in the preview: only
the verified selection returned in the guest home is eligible. A prior
host selection is never a fallback. The strict request refuses unresolved
guest custody, a shell entry, a missing transcript or an unsupported format
rather than saving a partial result. Verify with `bay checkpoint verify
POINT --key "$keys/session"`, not the automatic managed key.

```sh
bay keygen "$keys/session"   # once, in a private directory outside Bay and all projects
bay checkpoint create --include-session --key "$keys/session" --name before-edit -n
bay checkpoint create --include-session --key "$keys/session" --name before-edit --confirm PLAN_ID
bay checkpoint list
```

Review the adapter, conversation ID, working directory, sizes, retention and available space. The native transcript can contain sensitive text, including inactive branches. Bay saves the selected conversation and supported attachments, not unrelated conversations, account databases, private settings, other home files or process memory. The native package limit is 16 MiB. Use a separate 32-byte recovery key at an absolute path. Keep a second secure copy. Rotating an archive key does not rotate this key.

**OMP image copies.** Bay includes the referenced attachment once. It skips a PNG, JPEG, GIF or WebP display copy only when its native filename is recognized and its contents match a referenced blob. A changed or unrelated copy blocks capture. Restoring the image does not give a text-only model vision capabilities.

**OMP write history.** If the preview reports `change_journal_bytes`, the encrypted session also contains OMP’s `changes.jsonl` (adapter version 2). It can contain deleted or private file contents. Restore keeps those records beside the **new** conversation, without applying the edits to the project. Keep a matching Bay installation: older readers cannot import version 2. Plain version 1 conversations remain readable.

Bay accepts `Main` records from `write`, `edit` and `ast_edit` under `/work/repo`. Each file needs an initial null base (new file) or a verified copy of the previous text (existing file). Later changes can refer to that file’s previous record, including inline changes made between tool calls, deletion and recreation. Bay checks line ranges separately per file, not the resulting text against OMP’s checksum. Restoring history does **not** restore project files.

**What did OMP record?** `bay checkpoint browse POINT --conversation`
shows `inventory.recorded_changes` when the journal is present. Entry
verification, imported journal inspection, matching import comparisons
and conversation Restore previews use the same counts. `paths` counts
distinct recorded path strings, never filenames in the output. `write`,
`edit` and `ast_edit` count records, not calls or successful turns.
`gaps` counts records with an intervening delta. `deletions` counts edits
from nonzero lines to zero; `recreations` counts edits from zero back to
nonzero when the previous record for that path also ended at zero.
No project scan or replay occurs. Check the actual file comparison
separately. An absent summary is not evidence of zero edits.

**Existing-file history (adapter version 3).** `change_base_count` and `change_base_bytes` show how many unique prior file contents are included and their combined uncompressed size. These can include content that is no longer in your project.

**Large edits (adapter version 4).** OMP can store a large edit or an intervening change separately from the journal. `change_delta_count` and `change_delta_bytes` show the distinct payload count and expanded size. Bay checks every referenced base and delta for native size, checksum, UTF-8 and gzip integrity. It checks each change against the line count at that point in the file’s history, even on a repeated reference. It stores each payload once and restores the original compressed bytes. Use a reader supporting the indicated version. Combined limits: 4,096 distinct payloads, 16 MiB expanded across them, 1 MiB per journal record and 16 MiB for the complete package.

A missing predecessor, invalid range, indirect delta, conflicting use of one key as both base and delta, missing or unrelated change blob, nested agent artifact or unrecognized format blocks the session save. Preserve the complete private home in an encrypted workspace backup instead. An interrupted import can leave a sidecar without a transcript; Bay refuses collisions rather than reusing unknown files. Recover separately in a fresh fork.

Add `--scope paired --quiesced` on both commands to include the authorized original alongside a Draft. Stop external writers first, including for a Live capture (`--quiesced`). A host-only point cannot include a conversation. History marks the resulting point **+ encrypted session**. Normal rolling expiry applies; pin it if needed. Only this component is encrypted: the project history and active application files are not. Extraction, Apply and Git do not include the private component.

```sh
bay restore POINT --session-only --key "$keys/session" -n
bay restore POINT --session-only --key "$keys/session" --confirm PLAN_ID
bay entry select NEW_ID   # optional, after inspecting the recovered conversation
```

Use the same workspace, native adapter and working directory. Restore writes a new plaintext conversation into the private home. It does not overwrite, select or start it. The preview names the new ID. After a lost response check that ID rather than assuming the import failed. The key is not installed in the workspace.

**Occupied or reserved ID.** Repeating the same review can produce the same destination ID. Both preview and confirmation refuse if it is in use. History shows the conflict instead of offering confirmation. Keep the existing journal, recovered note and sidecars. Check `bay entry status --id UUID` for the current selection; it is not a list of imports. Compare the ID with the previous import result and inspect the native journal before selecting it. Occupancy alone proves neither a complete import nor a file restore. For a combined restore, inspect `bay checkpoint receipts --id UUID` and the current files before deciding whether to restore files separately. Use an independent offline fork if the original recovery is incomplete.

For a stopped guest, the refusal shows the guest selection separately from the occupied ID. Inspect its native journal before retrying. Host `entry status` reports guest management, not the guest's selection.

After `bay fork`, use `bay ancestry --id recovered` to find the source point. Preview `bay restore POINT --id recovered --session-only --ancestry --key "$keys/session" -n` and confirm with its own `--confirm PLAN_ID`. This copies only a new conversation into the fork's private home; the offline shell remains the default. Reinstall and approve the harness separately. There is no combined file restore from ancestry.

**Changed the default to a shell or moved to another subfolder?** Save the original adapter and project-relative directory alongside the checkpoint ID. Normally Bay uses the current entry or the fork's archived entry. If that changed, provide both original values on preview and confirmation. For example, for Pi started at the project root:

```sh
bay restore POINT --session-only --adapter pi --cwd project:/ --key "$keys/session" -n
```

Use `--adapter omp --cwd project:/backend` for OMP started under `backend`. Add `--ancestry` for a source checkpoint in a fork. The values must match the encrypted checkpoint exactly; they cannot move the conversation to a new directory, launch a harness or change the entry. These options apply only to session-only recovery.

**Files only** is the default, even for a point with a conversation. For **files and conversation**, replace `--session-only` with `--include-session` on both restore commands. Review all file changes. For Live this replaces the original folder; stop external writers first. For a paired point it restores the Draft, not the host. This is ordered recovery, not an atomic transaction across both directories: the new conversation is imported first and remains available if file restore fails. Re-preview files alone to finish. File Undo does not erase the recovered conversation. An encrypted checkpoint is not a full backup.

### Host and paired checkpoints

`checkpoint create` and `checkpoint reset` bind the selected directories by device and inode as well as content. Swapping in an identical copy with a different identity invalidates approval even when all file hashes, permissions and modification times match. Check your bindings, stop external writers and preview again. These checks do not freeze external editors.

After verifying a new checkpoint, Bay rechecks captured file, link and directory metadata on each selected side before publishing it. A detected change refuses the save without expiring older points. Stop writers, inspect the current files and repeat the preview before retrying. This is a last consistency check, **not** a snapshot: a writer can still race the final pass. Keep both trees quiet until the command returns.

On Linux a temporary inotify queue also watches up to 4,096 directories across the selected trees while capturing. This can catch edits to one side while Bay finishes checking the other. A queued change, watch loss or overflow cancels publication. If watches are unavailable or the tree is larger, Bay still hashes the files and checks metadata before publishing. No watcher persists after the operation, and silence never means the files are unchanged.

In History, **C** names a scoped save. The review shows the selected adapter, conversation ID and inventory, never transcript text. A different selection, journal or included note invalidates that review. When the optional conversation alone would exceed the budget, Bay saves the reviewed files with a `budget` warning if they fit.

**Choose coverage in History.** Stop the Bay, open `bay -i`, press **h**, then **c**. Hover or use **j/k** to compare Workspace, Host and Paired. Workspace saves the current project (the original in Live Mode). Only an exchange-enabled Draft offers separate Host and Paired saves. For original files, stop outside writers and confirm the path first. For a managed OMP or Pi entry choose whether to include the selected session if available, or choose **Files only** for this point. Host-only never includes a conversation. Review expiry and space, then press **Y** on the final page. Esc cancels. Check the new row for conversation coverage or a warning.

For the same reviewed workspace capture without a conversation, use `bay checkpoint create --scope workspace --files-only -n`, then repeat with `--confirm PLAN_ID` instead of `-n`. Live also requires `--quiesced`. `--files-only` works on paired saves too. It does not remove project files that contain sensitive data or change automatic capture preferences. For strict conversation capture use `--include-session --key KEY`.

**Before saving Host or Paired**, read `storage` and `retention` in the preview. `expiring` lists the rolling IDs the count limit would remove. A byte budget can remove more once the new data is known. Free bytes and inodes describe the host history store, not a guarantee that the capture fits. Confirming a low-space preview means **Save anyway**. Crossing the warning threshold invalidates the preview. A confirmation never overrides the hard reserve. Bay repeats the warning on stderr if space is still low after saving.

**How much file data is new?** In `checkpoint create -n` read `capture.files`. `logical_bytes` counts regular file contents on each selected side, once per hard-linked file within a tree. `new_objects` excludes existing addresses and counts shared files or chunks once across both sides. `estimated_bytes` rounds each missing object to whole storage blocks, including frame headers and assuming no compression savings. `storage.low` warns if that estimate would cross the byte or inode threshold, even if current space looks healthy. It excludes manifests, indexes, conversation data, filesystem metadata and concurrent writes. An existing address is not proof that its contents verify. Capture still verifies the data before publication.

In **History → Save**, compare **Logical file bytes** with **Estimated
file writes**. For example, if the same new file appears in both halves
of a Paired checkpoint, the review counts both copies but estimates
storage for the shared content only once. Even zero new file objects
can require space for the checkpoint record and encrypted conversation.

**Save only the original.** Stop the exchange-enabled Draft and external writers. To preserve the authorized host project without capturing the private copy, review the path and use the plan ID from the first command:

```sh
bay checkpoint create --scope host --quiesced --name before-import -n
bay checkpoint create --scope host --quiesced --name before-import --confirm PLAN_ID
bay checkpoint diff origin POINT --host
bay checkpoint extract POINT --out NEW_DIRECTORY --host
```

This is one rolling manual point, including ignored files and Git metadata. It never changes protection, transfers files or captures the private home. `coverage: "host"` has a host digest and a null workspace digest. Workspace Restore, Apply from this point, file sharing, paired comparison and extraction without `--host` refuse rather than substitute one side for the other. Use an earlier paired or host point for comparison when Beginning lacks a host component. Host-only points require the newer history reader; keep a verified independent backup before upgrading.

**Save both sides without merging.** Stop the exchange-enabled Draft and all external writers. `--quiesced` confirms they are stopped; Bay cannot pause unrelated host editors. Review the host path before confirming. Both complete project trees include Git data, ignored files and any secrets in them. Neither includes the private home.

```sh
bay checkpoint create --scope paired --quiesced --name before-review -n
bay checkpoint create --scope paired --quiesced --name before-review --confirm PLAN_ID
```

One rolling checkpoint records both trees and the comparison baseline's generation and digest. The trees may differ. Nothing is copied between them and protection does not move. Extract the Draft with `bay checkpoint extract POINT --out NEW_DIRECTORY` and the original with `--host` into another directory. The baseline digest identifies the comparison state; extraction does not roll back the exchange journal. If files or history change, preview again.

**Recover files without rewinding.** In `bay -i`, select a stopped
Bay and press **h**. Select the point, then **e** for its workspace
or **H** for its saved host tree. Press **b** for both sides of a
paired point. The **:** menu offers only available
sides. Type a new absolute directory under an existing private parent
outside the registry and original. Read the checkpoint, side, tree
digest and output path; press **Space** through longer reviews and
**Y** on the last page. A changed checkpoint or replaced parent
requires a new review. Extraction never overwrites a directory, runs
the recovered code, imports a conversation or changes either working
tree. Treat the extracted files as private and untrusted.
Keep the parent private and in place until the command returns.
**Files published; durability or location uncertain** means the rename
succeeded but the final sync or path check failed. Locate and verify
the published copy before retrying; the requested path may have changed.

```sh
bay checkpoint extract POINT --out "$lab/recovered" --paired
```

This publishes `recovered/workspace/` and `recovered/host/` together
under a new directory, even when their contents match. Allow room for
both copies. A missing side refuses the operation. This is not an
in-place Restore of both trees: Bay does not control outside editors or
provide a joint Undo journal for the original and Draft.

**Did the recovery directory arrive intact?** After a lost reply or
uncertain sync, keep the files quiet and compare them in place. Stop
the Bay first. Use the same ID and side as the original extraction:

```sh
bay checkpoint extract POINT --verify "$lab/recovered" --paired
bay ancestry extract POINT --verify "$lab/inherited" --host
```

Omit the side for Workspace. Use `--receipt` for files extracted from
a Restore receipt. A successful comparison prints `"status":"matches"`
and does not write, restore or run the files. It checks names, contents,
links, saved modes and modification times, including Git metadata. The
extracted root stays private (`0700`), not necessarily the mode of the
original. A pair must contain exactly `workspace/` and `host/`. Missing,
changed, extra or unavailable data fails verification. A match shows
present file agreement with the retained selection, not who created
the copy or whether it will survive a power loss. Do not combine
`--verify` with `--out` or `--dry-run`.

In `bay -i` → **History**, choose the saved point, then **4** to
check a Workspace copy, **5** for Host or **6** for both. For a pair
enter the directory containing `workspace/` and `host/`, not an
individual side. These actions also appear under **:** → **Check**
when the point has the corresponding files. **v** still checks the
saved checkpoint itself, not an external copy.

**Start a new history** only if you want to discard all retained checkpoints, including the protected one. Stop the Bay and external writers first. `bay checkpoint reset -n` lists the retiring timeline, changes since the newest retained **workspace** component and any separate host capture. A newer host-only save is not a Draft baseline. The byte estimate excludes objects reused by the new Beginning and Undo receipts; it is not a prediction of free disk space. Pinned saves block reset.

Use `bay export` first to keep a backup. `bay checkpoint reset` in a terminal asks you to type `reset`; Enter cancels. Without a terminal it only previews. `bay checkpoint reset --confirm REVIEW_ID` executes the reviewed replacement. Bay protects current files, not the last checkpoint. Host and Draft may differ: neither overwrites the other. Changed history or changed contents on either side invalidate approval.

**Require a matching backup before Reset.** On the host CLI, supply
all three backup options on both calls. Use a full single-workspace
export, not a group archive, incremental delta or local receipt.

```sh
bay checkpoint reset --backup "$disk/project.bay" --backup-key "$backup_key" \
  --backup-sha256 "$archive_pin" -n
bay checkpoint reset --backup "$disk/project.bay" --backup-key "$backup_key" \
  --backup-sha256 "$archive_pin" --confirm "$review_id"
```

Bay authenticates and compares the archive against the stopped source
again before starting the replacement. The review cannot be reused
without those options or for a different backup. With `--include-session`,
`--key` still selects the conversation key. The comparison covers the
full export's project, included home files, settings and local history.
It does **not** verify independent storage, conversation keys, separate
ancestry or later edits in a paired host folder. Keep the media safe
throughout Reset. The console and unguarded CLI still allow ordinary
Reset without a backup check.

Read **Stage before retiring** separately from the retiring bytes. The new Beginning must fit **before** old data can be collected. Check the available bytes and inodes. Reset asks for a fresh review if the projected low-space warning changes. Neither `--confirm` nor typing `reset` overrides the reserve. The estimate covers file objects, not metadata or encrypted conversations.

**Reset from History.** In `bay -i`, stop the Bay and press **h → Z**. This covers **all** checkpoints, not just the highlighted point or visible filter. For an original folder, confirm external writers have stopped before reading it. Page through the retiring timeline, current changes, receipt limitations and replacement conversation coverage. **Y** on the last page opens a separate prompt. Only typing `reset` and pressing Enter replaces history. Esc cancels. If another terminal saved work or edited a reviewed file, reopen the review. After an interrupted response, reload History and verify the protected Beginning before taking further action.

**Keep a conversation through reset.** Check `bay entry status`, then review the retiring checkpoints and selected conversation. The encrypted variant always requires a separate confirmation.

```sh
bay checkpoint reset --include-session --key "$keys/session" --quiesced -n
bay checkpoint reset --include-session --key "$keys/session" --quiesced --confirm PLAN_ID
bay restore origin --session-only --key "$keys/session" -n
```

The protected Beginning contains current files and the selected OMP or Pi conversation. A bound Draft needs authorized paired capture. Ordinary reset follows the current conversation settings and uses the managed key. Both variants retire historical copies but leave active transcripts in place. A changed conversation or private note invalidates an earlier managed reset approval.

A stopped microVM with no original can use the same external-key reset.
A microVM with a host source cannot: paired capture needs host exchange,
which is disabled for guests. Create a regular session checkpoint instead,
or return to a host-managed Draft and review exchange before resetting.

**Recover files from a retired history.** Reset preserves restore receipts, not every old checkpoint. `bay checkpoint receipts` lists their IDs. `bay checkpoint extract RECEIPT_ID --out NEW_DIRECTORY --receipt` extracts the complete workspace as it was immediately before that restore, including Git metadata. Use an absolute new path under a private directory outside Bay and the original. Review the files separately: the old receipt cannot authorize in-place Undo in the new history.

Reset checks the extraction data before retiring history. Missing or damaged receipt data blocks replacement. **New Beginning protected. Cleanup pending** means the replacement already committed. Don’t reset again. Fix the storage problem, then run `bay checkpoint list` and `bay checkpoint verify --all` while stopped.

After Reset, read the new history ID alongside `origin`. The receipt shows the number of retained restore receipts and the change in **history allocation** measured under the history lock. A negative number means fewer allocated bytes; a positive number means the new history took more. This counts shared filesystem blocks as reported for these files, not the change in free space. `bay -i` shows the signed change in History. With `--include-session`, the receipt goes to stderr so stdout remains `origin`. An unknown measurement does not undo Reset. Check `bay checkpoint usage` for the current allocation.

The host-owned `$BAY_HOME/workspaces/UUID/bay.toml` is the candidate, not the approved lock. Edit existing sections rather than duplicating tables. Review with `bay config refresh -n`, then use `bay config refresh --confirm REVIEW_ID`. Changing the candidate invalidates an earlier review.

**Why did this setting win?** On a stopped Bay, `bay config explain` prints approved TOML. `bay config explain --sources` compares active and candidate policy in JSON. Read `candidate_sources` for the winning input: built-in, registry `defaults.toml`, an exact profile revision, or the host-owned workspace `bay.toml`. Later profiles override earlier ones. Entry replaces the entire previous entry, so an omitted command does not leak through. A trigger attributed to `checkpoints.frequency` follows that preset unless explicitly overridden.

`bay config status`, `bay profile status`, settings refresh and scoped
`bay absorb --profile` or `--file` require a settled workspace. They
won't retire an abandoned controller socket or finish an interrupted
checkpoint, even with an earlier confirmation. Check `bay status` and
finish the indicated recovery first. Then preview the settings again.

**Approved versus proposed.** `active_sources` records the winning policy sources at enrollment or the last approved refresh. `candidate_sources` reports today’s inputs. For one field, compare `active_source` with `source`. A change of winner can mark settings pending even if the value is unchanged. Changes to a hidden default are not a change of winner. This is a record of effective values and sources, not a copy of every defaults file. `pending` compares the full configuration, not just the displayed sections. Reading it never approves, installs or launches anything.

**Can I check the approved value when an edit is broken?** On a stopped
Bay, `bay config explain --approved checkpoints.on_stop` reports the UUID,
generation, field, effective `active` value and `active_source` in JSON.
It does not read today's defaults, proposed preferences or profile heads.
Use `entries.check.all` for a named preset called `check.all`. Omit the
field for the approved settings view from `--sources`, including shutdown
behavior. Keep this output private: a startup field or full view can
contain arguments. No candidate or `pending` verdict means **not checked**,
not that settings are current. Legacy provenance can be null.

Enrollment and `--sources` include implicit settings too. For example,
`lifecycle.empty_grace_seconds: lifecycle.empty_preset` means the delay
comes from the chosen preset. An explicit zero instead names the file or
profile that supplied it. `network.required: built-in` means no required
routes; `updates.approval: built-in` means individual review.

**Will changing the preset cost me a recovery point?** In `bay -i` press
**i**, or run `bay config refresh -n`. Look for automatic saves being
removed or added and a change of timer. `bay config explain --sources`
lists the same messages in `checkpoint_trigger_changes`. Bay compares
effective triggers after overrides, not preset names. If Stop coverage
is removed, use `bay stop --checkpoint` for an explicit recovery point.
A guest Open trigger covers cold opens only, not reattachment. A
migration preview reports that change even if `on_open` stays on.
Press **X** in `bay -i` to compare all five barriers before selecting
an image. `bay config explain barrier` also lists `checkpoint_trigger_changes`
for each target, assuming the current checkpoint settings. Removing
the pre-Apply trigger does not disable protection after a matched Apply.
More frequent saves can push older unpinned manual
points out of rolling history; `retain = "all"` removes only the count
limit. Reviewing these changes does not create or retire checkpoints.

**Would removing a local rule enable more automatic saves?** Use
`bay config explain checkpoints.interval_minutes` or replace the field
with `on_open`, `on_stop`, `on_handoff` or `before_write`. Compare
`trigger_effects.active`, `candidate` and `without_override`. Each
shows `effective` settings and `trigger_changes` relative to the approved
Bay. For example, deleting `interval_minutes = 0` may uncover a profile's
five-minute timer without changing `before_write = []`. Removing that
empty list separately may enable pre-write saves. Review the warning
about older manual saves before adopting either change. A null fallback
means no local override; an error means the hidden value is incompatible.
This preview neither saves work nor edits settings.

**What if I remove just the preset?** Run `bay config explain checkpoints.frequency`
or `bay config explain lifecycle.empty_preset`. Compare `preset_effects.active`,
`candidate` and `without_override`. For example, inheriting Frequent can
enable Open and Handoff saves while `on_stop = false` and `before_write = []`
still suppress those events. An explicit zero-second grace overrides Gentrix;
`on_empty = "keep"` makes the delay inactive. `guest_managed` means the
host does not monitor an empty guest terminal. A null fallback means no
workspace preset to remove. An error means the inherited choice cannot
be used with the proposal. Nothing is edited or adopted.

An older lock without provenance reports `active_sources: null`. Bay does not guess the original sources or rewrite the lock on discovery. Use individual `config refresh -n` and confirm after review to begin recording them. If an input is malformed or missing, plain `bay config explain` still prints the approved lock. `[origins]` is reserved for the lock; a project file named `bay.toml` is never a policy source. A migration records its forced offline setting as a workspace override. A recovery fork records the new offline preferences, not the source computer’s authority. Older previews can reject new locks; keep registries separate and use the [rollback procedure](#rehearse-an-upgrade-and-rollback).

For one field, run `bay config explain checkpoints.retain`. Compare `active` with `candidate`; `layers` lists explicit values from lowest to highest precedence, discarding replaced sections. If a workspace override hides an earlier value, `without_override` shows that source and value. For a checkpoint trigger without an earlier override, it shows the selected frequency’s behavior. `null` means no individual fallback is shown, not permission to remove a required field. Entry and barrier selections must be reviewed as a unit. Use `bay config refresh -n` after editing to see the full adoption impact.

`bay config explain checkpoints.compression` shows `storage_effects`:
how Bay would store new file objects and whether you could add pins.
Use `checkpoints.deduplication` or `checkpoints.allow_pinning` to
preview removing that override instead. `without_override` keeps the
other proposed settings. An error there means the hidden setting needs
repair before removal. Changing these options does not rewrite existing
objects or release pins.

**Will removing an override stop my Bay sooner?** Run `bay config explain
lifecycle.empty_grace_seconds`. Compare `shutdown_effects.active`,
`candidate` and `without_override`. Removing a local zero exposes a
lower explicit duration first. Only when no duration remains does the
preset supply the delay. `effective_seconds: 0` means immediate shutdown
once empty; `null` means this timer is inactive. Check `inactive_reason`
to distinguish Keep from guest-managed shutdown.

The same comparison works for `lifecycle.on_empty`, `lifecycle.on_detach`
and `lifecycle.idle_shutdown_minutes`. Only the selected override is
removed in the preview. For example, removing `on_empty = "keep"` can
reactivate the empty timer without changing the separate idle timeout.
Review the complete proposal with `bay config refresh -n` after editing.

**What would start if I removed this whole section?** In a private host terminal, run `bay config explain entry` or `bay config explain barrier`. Compare `active` and `candidate` with `without_override.value`, the lower layers without the workspace section. `without_override` is `null` when there's no local section to remove. Check `sources` inside it for each field. Entry shows configured `argv` and `cwd` plus the base command and directory inside the Bay, before any resume arguments. A local shell can hide a profile command; a Process choice can hide an image. This output may reveal command arguments.

Read `without_override.settings_compatible` before removing the section.
Bay checks the inherited choice against the rest of the proposed settings.
An invalid hidden definition can report an error instead of a command.
`without_override.migration_required` compares the fallback to the approved
barrier and image. Even a compatible fallback may need migration. No tools
launch, no images are opened and no directory availability is checked.
Use a reviewed migration for barrier changes.

`migration_required` compares the **current proposal** to the approved barrier and image, not the hypothetical fallback. If true, the proposal is shown without validating it for launch. A shell at the project root uses `/bin/sh` on either VM and `/bin/bash -i` on Process, Container or gVisor. In a microVM, manual entry (`none`) and a shell configured with a subdirectory use `/bin/sh -i`. Removing only `[entry]` keeps the proposed barrier.

**Missing Live folder?** Use `bay config explain --id UUID` to inspect
approved settings on a stopped Bay even if the original was moved or
replaced. This does not authorize a replacement folder. Explanations
do not settle interrupted operations or remove a stale terminal socket.
Finish pending recovery first. Refresh still requires the approved
Live directory.

**Lost or damaged `bay.toml`?** On the host, stop the Bay. Save its
approved settings to a **new private file outside the workspace**:

```sh
(umask 077; set -C; bay config explain --id demo --preferences > "$HOME/demo-recovery.toml")
```

Only use a successful, complete export. This is editable TOML for the
**same Bay**, not the original text. It includes local paths, startup
arguments and approved peer policies. Keep it private. It fixes profile
revisions and writes effective settings explicitly, so later defaults
and channel updates won't silently replace these values. It contains
neither the profile files nor credentials supplied by the broker.
For another machine use a configuration kit or full backup instead.

Keep a separate copy of any broken candidate. Inspect the export before
using it as the host-owned `bay.toml`. Review `bay config refresh -n`
and confirm only after checking the new review. This changes provenance;
remove individual overrides or restore followed profile names only if
you intend to follow updates again. Invalid global settings or missing
profile revisions must still be fixed before approval.

**Changed the barrier in a settings file?** Settings shows **Barrier
change not applied**. Refresh cannot switch providers or images, even
if the target image is installed. Inspect the proposal privately with
`bay config explain barrier`. Save any local edits separately and return
`bay.toml` to its approved contents before reviewing `bay migrate`.
For a compatible proposal, `bay config explain --sources` and field
explanations still show other edits, such as retention and its expiry
impact. `migration_required: true` means these values cannot be adopted
by Refresh. Inspection does not verify the proposed image.

For a changed barrier, `bay config explain barrier` also shows
`migration.target_args`, for example `["--barrier","process"]`. Use
these arguments with `bay migrate --id UUID --key KEY --out NEW_BACKUP -n`.
`migration.removed` names protections the switch would drop, even before
you install the target image. For example, gVisor → Process drops
`userspace_kernel` and `image_toolchain`. An empty array means no listed
loss, not that the new image is trusted. An unsupported provider or
digest format gives `null` for both `target_args` and `removed`. Check
`needs_draft` before leaving Live and `local_edits` before replacing
any preferences. `needs_entry_override: true` means the **approved**
startup cannot carry over; add `--entry shell` or `--entry none` to both
preview and confirmation. Other proposed settings aren't adopted by
this operation. Only the separate migration preview checks the installed
target and reviews the actual transition. Never execute candidate text
as a shell command.

On interactive cold open of a Process, Container or gVisor Bay with a
terminal for stderr, type `open` to keep using the approved barrier;
Enter cancels. If stderr is redirected, cold `bay` or `bay open`
refuses this change of context rather than hiding the question. This
does not disconnect an existing run. `start`, `exec`, explicit `shell`
and VM launches do not use this prompt. No new boundary is implied by
an edit.

In **Next open** (`p`) and full `bay status`, a barrier change gets a
separate warning. `bay plan` and `bay status --json` include
`migration_required`: true for a detected barrier or image change, false
for an evaluated proposal needing no migration, null if Bay cannot
evaluate it. The compact observer format stays unchanged: a migration
still reports `settings_review: unavailable` and needs attention.

`bay status` and `bay plan` compare the approved settings with the current defaults, profile revisions and workspace overrides. `settings_review` is `current`, `pending`, `unavailable` if Bay cannot evaluate the candidate, or `interrupted` during an incomplete adoption. Only `current` clears `settings_pending`. Entry and network still describe the approved lock. Run `bay config refresh -n` to inspect changes or diagnose an invalid candidate; checking status never installs profile files.

**Which global file did I approve?** Enrollment and `bay -i` → Settings show its SHA-256. Compare `active.defaults_sha256` with `candidate.defaults_sha256` in `bay config explain --sources`. The lock keeps the resolved settings and a fingerprint of the exact global file, not its comments or overridden commands. A comment-only edit changes that fingerprint and expires a pending refresh approval. Use `bay config refresh -n` to compare, then confirm separately in each Bay that should adopt the revision. A null active fingerprint means no recorded file (including older locks); a null candidate means the file is absent. Keep the file separately to reuse the original defaults on another machine.

**Which Bays need review after I edit defaults?** `bay list --defaults-review`
shows UUIDs whose recorded revision differs from today's `defaults.toml`.
`changed` includes comments and overridden values. `unrecorded` means a file
exists now but the lock has no fingerprint (including older locks); `removed`
means a recorded file is now absent. Two absent fingerprints produce no row.
`--json` adds the approved generation. An unreadable lock gives `unavailable`
with a null generation and a nonzero exit. An unreadable global file or
a different revision at the end of the scan suppresses the report.
This compares bytes only. It does not validate proposed TOML, inspect running
agents, read workspace proposals, or apply changes. Preview each affected
Bay separately with `bay config refresh -n --id UUID`.

An absent `$BAY_HOME/defaults.toml` means no global overrides. A symbolic link, even one whose target is missing, is **not** an absent file. Enrollment and refresh refuse it. Restore a private regular file or remove the link deliberately, then review again. Existing Bays retain their approved settings.

**Keep a global revision for independent updates.** Before editing or
removing the file, select a stopped Bay that already approved it:

```sh
bay config retain-defaults --id demo -n
bay config retain-defaults --id demo --confirm "$plan"
```

This is opt-in. It stores the **entire plaintext file**, including comments
and shadowed commands, privately at `$BAY_HOME/defaults-history/SHA256`.
Do not put secrets there. The copy is shared by all Bays with that exact
fingerprint. It is not an exported settings kit or a new global default.
Check `settings_signer_sha256` in the review. When set, the selected
Bay's Settings operator must sign `retain-defaults` on a private terminal.
Adding, removing or replacing the effective signer invalidates the review.
Repeat `-n` to check `retained` after a lost reply; do not replay the
approval. If Bay reports publication with unconfirmed storage or contents,
check the registry mount and verify the retained revision before relying on
it. A visible file alone does not prove the write survived a crash.
No timer prunes it. On filesystems supporting anonymous temporary files,
the plaintext has no directory entry until publication. On other mounts
a crash may leave a private staging file in `defaults-history`; the
inventory counts unexpected entries without adopting them as revisions.
Removing the copy removes this fallback for every matching Bay.

**What changed in the global file alone?** On a stopped Bay, run
`bay config explain --defaults --id demo`. Compare `approved_sha256` and
`current_sha256` (null if absent). With a matching file (`current`) or
a verified historical baseline (`retained`), `changes` lists added,
removed and changed top-level sections without showing their values.
Different fingerprints with `changes: []` can mean a comment-only edit.
`unrecorded` or `not-retained` gives `changes: null`: the previous file
is unknown, not necessarily empty. A damaged historical copy needed for
comparison causes refusal. The command checks TOML, section names and
schema, not whether the new settings will work. It ignores pending local
edits and does not resolve profiles. Use `bay config refresh -n` for
the combined effect before adopting anything.

Use `bay registry defaults` to inventory private plaintext copies even
after removing `defaults.toml`. Each SHA-256 lists the registered Bay UUIDs
whose approved settings referenced it when sampled. `verified` means the
stored bytes match, not that the settings can be adopted. `not-retained`
is normal unless you expected a copy. `unavailable` means the stored
entry failed verification. Unexpected names and unreadable locks are
counted without printing them and make the command exit unsuccessfully.
`unrecorded_workspaces` counts locks without a fingerprint. This is not
a deletion review: an empty reference list excludes quarantined Bays,
Trials and offline copies. The command never reads the current global
file, private workspace proposals or tracked sources.

Scoped profile and tracked-file updates and checkpoint override removal
can reuse the verified revision if the current global file changed or
disappeared. They still check the approved baseline. An unsafe link or
damaged retained file is not a fallback. Full refresh, new enrollment and
group refresh still review today's defaults. Older locks without a
fingerprint cannot select historical bytes.

**After an interrupted settings update**, keep the workspace stopped. Run `bay config recover --id UUID -n`. Check which generation will remain, then use `bay config recover --id UUID --confirm PLAN_ID`. If the previous profile set is still installed, Bay rolls back unfinished managed writes and keeps the current approved settings. If the new profile set committed first, Bay finishes the previously approved generation. If both locks already committed, recovery verifies them and clears the interruption. It never starts a terminal or silently follows today's profile channel. Newer edits still need review. For an old preview with only a review hash, Bay may require the exact original inputs. Never delete the recovery files. Preserve conflicting private edits separately before retrying.

If `lower_retention_next_save` is present, review `expiring`, the encrypted session subset and the byte budget. No checkpoint expires during recovery. Changes to the rolling queue, pins or budget invalidate confirmation of a lower limit. Recovery refuses an unknown home ledger, conflicting managed edits or changed rollback decisions. A missing ledger is not proof that the last profile was removed.

Recovery approval is local to the reviewed workspace directory, private
home and interruption marker. Without creation times, metadata changes
can also require another preview. If storage was replaced, even with an
identical copy, inspect it before requesting a fresh preview. This does
not repair other bindings such as exchange custody. Previews from
older versions must also be renewed. Never copy a confirmation ID as
part of a move.

**Lost recovery result?** “Recovery committed” means the settings
transaction finished but the reply failed. “Storage sync or verification
failed” means cleanup was visible but the final state is uncertain.
Do not repeat the old approval. Keep the Bay stopped, inspect
`bay status --id UUID`, and preview recovery again only if the
interruption remains. Check any pending exchange separately. Once
settled, use `bay config explain --approved --id UUID` to see the
installed settings without parsing a newer proposal.

`bay -i` shows preference status for the selected workspace. When opening a stopped Process or container workspace interactively, `bay` offers **review** if settings changed. Enter keeps the old approved settings for now. Type `review` to see both versions and profile file changes, then `adopt` to approve that exact version. `cancel` exits without opening. Reattaching does not prompt or replace running settings. `bay shell` bypasses the offer, not the approved policy.

Missed a change while Bay was stopped? The next check compares current revisions, without replaying intermediate ones. If the profile catalog is unavailable, a cold Process launch can still use intact approved local copies. A missing or edited managed file **inside** the Bay is different: preserve the private changes separately and repair the approved copy before opening. A conflicting preview gives no review ID. A conflict discovered at confirmation leaves the prior lock and private edits intact without starting an update.

Select at most 128 profiles. Each resolved channel may appear only once:
`daily`, `@daily` and a pin for `daily` all select the same channel.
Two **different** channels can publish identical content. Bay checks
each channel separately even when their approved digests match.

**Which approved profiles have updates?** After Stop, run
`bay profile status --updates --id "$id"` in a private host terminal.
The JSON lists channels in approved order, each `approved` digest and
the `published` digest for a readable followed channel. `current` means
those digests match; `changed` means they differ. `pinned` never consults
the head. `unavailable` means Bay could not verify a followed head, not
that the channel was removed. Check `counts.unavailable` before relying
on a zero change count. No new journal observation or approval is created.

This works with broken pending preferences. It does not check tracked
host files or installed copies. For a changed channel, compare with
`bay profile status --compare NAME@DIGEST` and review adoption separately
with `bay absorb --profile NAME -n`. Neither the report nor a comparison
authorizes the new version.

For a trusted display that needs counts only, launch
`bay adapter profile-updates UUID`, require `profile_updates_v1` and call
`client.profile_updates(&owner, uuid, generation)`. The timestamped sample
reports `total`, `pinned`, `current`, `changed` and `unavailable`, not
names, hashes, paths or file contents. A busy profile catalog marks
followers unavailable; busy workspace custody refuses the sample.
Confirm Stop first. Discard stale samples and reconnect after a settings
change. The pipe cannot publish, adopt updates or inspect other Bays.

### Repair a managed file without adopting a newer profile

Entry, settings, manifest and managed-file reports describe the moment
Bay inspected the workspace. A blocked output pipe does not keep it
stopped. Repair releases the workspace after committing, before delivering
the receipt. If another terminal changed the workspace in the meantime,
inspect it again before relying on an old report.

In **`bay -i`**, select the stopped Bay and press **M** (or search `:managed file`). Use a private host terminal. With a Settings key, inspection directs you to the signed host command below. Otherwise the first **Y** lets Bay show the first conflicting destination and installed revision, not file contents. The second **Y**, after the last review page, restores just that copy. **Esc** cancels. A changed file or transfer hold invalidates the repair. Press **M** again to check remaining files. This does not adopt the newer profile or start the Bay. To choose a particular destination rather than the first conflict, use the commands below.

Use the **destination relative to the private home**, not a host source path.
For a microVM or Full VM Draft, finish Stop first. Inspect and repair the
returned private home, never the active disk or a stale host copy. The next
cold launch imports the repaired file. Bay refuses inspection and repair
during a transfer hold, unfinished guest return or while controller
endpoints remain after interruption. Check `bay status --id UUID` and
finish controller recovery before reviewing the repair again. The file
check does not remove stale endpoints. This is newer than the frozen D6 kit.

To see **all** managed destinations in one pass, run `bay profile status --files --id "$id"` in a private host terminal. Read `managed` in the JSON result: `verified`, `missing`, `content`, `permissions` or `content_and_permissions` compare each private copy with the installed revision. `unavailable` means Bay could not safely check that path (for example a link); investigate before repairing. A successful report does not mean every row verified. No seed files, file contents or private hashes are reported. This check neither follows channel updates nor repairs anything.

To find affected Bays first, use `bay list --managed-review [--json]`.
This explicitly checks installed **private copies**, not published updates
(`--profile-review`). It lists UUIDs with conflicts or incomplete checks,
not destinations. A missing file, changed bytes or changed permissions
count once per destination. JSON includes the approved generation.
An unreadable destination increments `unavailable`; an entire Bay that
could not be inspected (including a busy or running Bay) has null counts.
Incomplete checks return nonzero even when other rows succeeded. Known
conflicts alone do not fail the command. Only an empty **successful**
report means no managed conflicts were found. Each inspection is separate;
check the selected Bay again before repair.

`bay status` shows the first managed-file conflict and a preview command. In `bay -i`, **p** (Next open) and **i** (Settings) direct you to that private host command without displaying filenames. `bay plan` distinguishes `managed_files: verified`, `conflict` (with `managed_conflict`), `unavailable` and `not_checked` (including running workspaces and those still in guest custody). This check is independent of `settings_review`: preferences can be current while an edited file blocks opening. Resolve an interrupted exchange first. A pending settings change is not a repair. Use `./` before names that resemble options, such as `./--id`.

```sh
bay profile repair .vimrc --id "$id" -n
bay profile repair .vimrc --id "$id" --confirm "$plan_id"
bay config refresh --id "$id" -n  # separate review of newer settings, if wanted
```

Check `profile`, `target` and `preserved` before confirming. Bay uses the installed, approved revision even if the catalog or original source is unavailable. A missing file has `preserved: null`. For a changed file, Bay saves its bytes first at `$BAY_HOME/workspaces/<UUID>/profile-recovery/<number>` (the `preserved` path relative to the workspace record). This is a **plaintext**, owner-only host file outside the agent home, checkpoints and workspace exports. Treat it as potentially sensitive. Keep a separate secure copy before retiring the workspace if you need those edits.

Only the listed file is restored, with mode `0400`. Seed files, links, unsafe files, unknown targets and mismatched locks are refused. No change to the host source, profile channel, settings or history. Repeat for each conflict. If interrupted, preview again: existing recovery copies are never overwritten, and a fresh review may save another copy. If the target already matches, there is nothing to repair. For interrupted **settings adoption**, use `bay config recover -n` instead.

**Lost the repair output?** With the Bay stopped, run `bay profile status --recovery --id "$id"`. `recovery.count` and `bytes` describe the remaining plaintext copies and their total logical size. `latest` is the highest numbered copy relative to `$BAY_HOME/workspaces/<UUID>/`, or `null` if none remain. The inventory reads metadata only. Numbers may have gaps.

**Which edits did I preserve?** On a stopped Bay, use a private terminal:

```sh
bay profile status --recovery --list --id "$id"
bay profile status --recovery --list --after 16 --id "$id"
```

Read `page.copies` in numeric order. Use the returned `page.next_after`
instead of guessing the next number; null ends the list. Each call is a
fresh snapshot. Bay checks at most 16 copies per page, skipping gaps.
A bad record on that page stops the report; later pages aren't checked
until requested. The output can identify private destinations but never
prints the edits. Without `--list` or a number the report stays metadata-only.

For `profile-recovery/3`, use `bay profile status --recovery 3 --id "$id"`
in a private terminal. Bay checks the copy's bytes, workspace UUID,
number, target and pinned profile against the host-only checksum in
`profile-recovery-index/3`. It shows the original
managed target, pinned profile and size, not the file contents. A missing
record (older copy or interrupted repair) gives a null target and profile.
A malformed record or mismatched copy fails the check. Both directories
are private plaintext outside exports. This is not a signature or proof
that repair finished. Check `bay profile status --files` separately.

`bay trash list` and quarantine reviews show `profile_recovery` when that directory exists. Purge warns before permanently losing preserved copies. If `unavailable` is true, purge is blocked. Restore the Bay and inspect the private recovery directory before trying again. Quarantine and restoration move these files with the workspace record; neither copies them into the agent home.

### Import a curated directory

Prepare a standalone directory containing only reviewed, nonsecret files. Never point this at your home or a login directory. Use `--to` for a destination prefix under the private home, or omit it to preserve paths. Overrides are exact source-relative files.

```sh
bay profile diff-tree --channel daily --mode managed --seed .vimrc "$lab/curated"
bay profile publish --channel daily --approve-scope "$scope"
bay config refresh --id demo -n
```

Review the diff before using its scope digest. Managed files follow approved updates; seeds initialize private files without replacing later user edits. Importing is a snapshot, not a watcher. Repeat the review after edits; removing a file from the input does not remove a previous mapping. Review adoption separately for an existing follower.

Wait for `diff`, `diff-file` or `diff-tree` to exit successfully before
publishing. A paused pager does not reserve the channel. If another
terminal records a review or publishes while the diff is printing, Bay
refuses the stale review even if its digest was visible. Run the diff again.

**Follow several files as one update.** After publishing the curated directory, list only the managed files you want Bay to check. Repeat `--to PREFIX` if the import used a destination prefix. Each `--file` is relative to the curated directory, not to your home.

A busy catalog can temporarily report `unavailable` in `plan` and `watch`.
The continuous watcher keeps watching. A slow `update -n` preview does not
block publication. If the source, binding or published revision changes
while you read, confirmation checks them again before writing.

```sh
bay profile track-tree --channel daily --file editor/init.vim --file skills/review.md "$lab/curated" -n
bay profile track-tree --channel daily --file editor/init.vim --file skills/review.md "$lab/curated" --confirm "$tracking_review"
bay profile update --channel daily -n
bay profile update --channel daily --confirm "$publication_review"
bay config refresh --id demo -n
```

Only track a dedicated nonsecret directory. Keep sealed inputs and keys outside the **entire** directory. Bay checks the named files, not their siblings. Adding a new file does not expand the selection. Seeds cannot be tracked. A missing, linked or unsafe file blocks the whole update; no other file advances on its own. Review publication after an edit, then approve adoption in each Bay or an opted-in follower group. `watch` and `untrack` below apply to the selection as a unit. To change the selection, untrack first.

### Follow a host file without mounting it

Use one local channel per tracked file. Start with a reviewed, ordinary UTF-8 configuration file, not an account file. The following example assumes `$lab/editor` already exists. Inspect the diff and use its last digest for `published`. Never use a project-controlled source for startup files.

```sh
bay profile diff-file --channel editor --mode managed --to .vimrc "$lab/editor"
bay profile publish --channel editor --approve-scope "$published"
bay profile track --channel editor --to .vimrc "$lab/editor" -n
bay profile track --channel editor --to .vimrc "$lab/editor" --confirm "$tracking_review"
bay enroll demo --empty --profile editor --network off
```

Tracking authorizes **reading only that absolute path** for comparison. The filename, contents and destination must match an existing managed mapping. Signed channels, seeds, symlinks and multiply linked files aren't eligible. The binding stays in the host catalog, not in a workspace backup. A missing source never removes the installed copy.

`bay status demo`, `bay plan demo` (`source_notices`) and a cold interactive open check for drift. Pinned revisions don't follow changes. For continuous notifications run `bay profile watch --channel editor` in a host terminal. It checks every five seconds, prints only channel and state transitions, and exits on Ctrl-C or when untracked. It doesn't wake a Bay. No watcher is needed to catch changes at next open.

In `bay -i`, press **i** or enter `settings` in plain mode. **Approved profiles** shows each revision in application order. **Following** checks a channel for updates; **pinned** stays on the selected revision. A **Host check** notice can appear before publication, even with no pending settings. After publication, compare the approved and proposed revision digests before reviewing adoption. Opening Settings does not publish or install anything.

For one redacted report, use `bay profile watch --channel editor --channel daily --once`. Bay prints each selected channel in order, even if another is unavailable. Unavailable sources give a nonzero exit after the report. Changed files or untracked channels are not errors. Omit `--once` for continuous monitoring. When a poll finds a channel untracked, the watcher drops just that channel and exits when none remain. Restart it to monitor a dropped channel again. If you untrack and rebind between polls, the watcher can see the new binding without noticing the gap. Choose `--once` or `--desktop`, not both.

**Which files changed?** In a private host terminal, add `--files` to `--once`. For example, `bay profile watch --channel daily --once --files` shows the published and candidate revision hashes, changed destinations relative to the private home, and old and new byte counts. Equal sizes can still mean changed content. No host source paths or file contents are printed. An unavailable selection shows no partial file list. This compares sources to the published channel, not a Bay's installed revision. Use `bay profile update --channel daily -n` for the full private review before publishing.

For an optional desktop alert use `bay profile watch --channel editor --desktop`. On Linux this needs `/usr/bin/gdbus`, an explicit local Unix session bus and a desktop notification service. Alerts may appear on a lock screen. They distinguish a change from an unavailable source but omit channel, workspace, paths, content and errors. Repeated edits while already changed do not repeat the alert. If delivery fails the terminal watcher continues. There is no background service or automatic approval.

After editing the source, review and publish the exact new bytes, then review adoption in each stopped Bay. The two approvals are independent. Publication alone changes neither a running session nor its next approved entry. A later edit requires another publication review.

```sh
bay profile update --channel editor -n
bay profile update --channel editor --confirm "$publication_review"
bay config refresh --id demo -n
bay config refresh --id demo --confirm "$adoption_review"
```

To stop monitoring, run `bay profile untrack --channel editor -n` and repeat with `--confirm REVIEW_ID` instead of `-n`. This works even after the source disappears. It preserves published revisions and private copies. To move the source, untrack first, then review the new binding.

New or reconstructed local channels and existing ones upgraded by
Track use a head format older controllers cannot read. Bay still reads
existing local and signed heads. Track leaves the published digest unchanged;
a pending publication review needs a fresh diff. Track approvals are
single-use. After untracking, review again even
for the same file or tree at the same path. Rebinding also retires prior
Update, Untrack and tracked-file Absorb reviews, even for identical bytes.
If installation was interrupted, check `bay profile watch --channel editor --once`
before requesting another review.

Untrack checks the installed tracking permission, not the channel head,
published files or host source. You can withdraw it even if those are
unavailable. A publication does not cancel a pending withdrawal, but
a replacement grant does. For new grants, reconstructing the channel
head does not restart source checks: untrack and review tracking again.

**Which grants need upgrading?** `bay profile tracking` lists channel
names and grant states as JSON without opening host sources or published
bundles. `bound` means the grant matches the channel's current tracking
identity. `legacy` lacks that protection: Untrack and review Track again.
`unavailable` means the grant or head could not be verified, not that
permission was withdrawn. The list omits untracked channels. Use
`bay profile tracking --channel editor` to check one channel, including
an explicit `untracked` result. Inspect the returned states even on exit
zero. This checks permissions only; use Watch for actual source changes.

**Choose an update interactively.** In `bay -i`, inspect Settings with
**i** (`settings` in plain mode). A changed followed revision can show a
single-profile preview command next to the approved and proposed digests.
`bay config explain --sources` lists these channel names in
`profile_updates`. These are review suggestions, not readiness checks.
In the full-screen
library press **u** on a stopped Bay. At **Preferences changed**, enter
`profile editor`, `file editor` or `review` for all settings. Inspect
the full private review before typing `adopt`. Enter defers. The library
leaves the Bay stopped. On a cold interactive Process open the same choice
continues into the Bay; reattaching does not prompt.

**Take one tracked file, not a whole profile.** After publishing the
change, review the stopped Bay by tracking ID (the local channel name,
never a filesystem path):

```sh
bay absorb --id demo --file editor -n
bay absorb --id demo --file editor --confirm "$file_review"
```

Only the contents of that existing managed mapping may change. Bay
rechecks the source against the publication. If the file changed again,
review publication again. Moving its tracking grant invalidates the old
approval even for identical content. Tree tracking, changed settings,
other changed files or new mappings require a separate profile review.
This command does not publish, accept other host edits or write to the
source. A profile approval and a file approval are not interchangeable.

**Take just the editor update.** Stop the Bay. If both `editor` and
`style` have new revisions, Absorb can take one without accepting the
other. Use the channel name without `@`, even for an `@editor` reference.

```sh
bay absorb --id demo --profile editor -n
bay absorb --id demo --profile editor --confirm "$review_id"
```

Review the entire selected revision, including effective settings, private
home destinations and possible retention changes. Omitting `-n` still
previews unless you supply `--confirm`. This does not publish source edits,
copy host project files or change which channels you follow. Other profiles
keep their approved revisions, even if another update arrives during review.
A changed selected revision needs a new review. A fixed pin, an unknown
name or an already current revision has nothing to absorb. Reconcile edits
to `bay.toml` first. If global defaults changed, scoped review requires
their exact approved revision saved by `bay config retain-defaults`.
`bay config explain --sources` lists `profile_updates` for approved
followers even if today's defaults no longer include those channels.
This is a suggestion, not a successful preview. `bay config refresh
-n` previews **all** pending settings together; its approval is separate.

If another terminal renames the Bay or adopts settings during selection,
Bay refuses a stale review with `Workspace changed`. Check the UUID and
repeat the preview. This applies to scoped profile and tracked-file Absorb
as well as host file transfers.

When a profile revision changes, review covers the workspace directory
and private home that will receive the files. Replacing either with an
identical copy requires another preview, including for follower batches.
On filesystems without creation times, directory metadata changes can
also invalidate a review. Renew pending profile approvals after upgrading.

`settings generation exhausted` is different: the next revision would
not fit in `bay.lock`. Keep the existing workspace and its backup. Do
not reset the counter by hand or reuse an earlier approval.

**One approval for selected followers.** Individual review is the default. To participate, add `[updates]` with `approval = "followers"` to each host-managed `bay.toml` or its reviewed profile settings and approve that change individually. Override with `approval = "individual"`. Participation never installs future updates automatically.

Removing just the `approval` line from `bay.toml` leaves an empty
`[updates]` section. Bay inherits the profile rule, or `individual` if
there is none. **To opt out even when a profile opts in, explicitly set
`approval = "individual"`.** Review the change with `bay config refresh -n`;
editing the file alone does not change the approved rule.

Use `bay config explain updates.approval` to check the approved rule, proposed rule and what removing a local override would restore. If Bay cannot read the proposal, **i** in the library or `settings` in plain mode still shows verified approved values. **Approved only** means comparison failed, not that the files agree. Run the displayed `bay config explain --id UUID --sources` in a private host shell for diagnostics, repair the inputs, then review again.

```sh
bay profile refresh --followers team --dry-run
bay profile refresh --followers team --confirm REVIEW_ID
```

For signed profiles the review binds each recipient to the verified
release sequence, not just the file digest. A new signature at a higher
sequence requires a new review even if the bytes are identical. Bay
rechecks each recipient before updating it. If a release changes midway,
inspect the reported recipients before retrying: earlier updates can
already be committed.

For just one published tracked data file, use its channel ID instead:

```sh
bay absorb --file team --followers -n
bay absorb --file team --followers --confirm "$file_group_review"
```

With no UUIDs these commands review the registry, not the current folder.
To update only specific Bays, list their full UUIDs after the channel
name (after `--followers` for a tracked file). Do not add `--id`.

```sh
bay profile refresh --followers team "$first" "$second" -n
bay profile refresh --followers team "$first" "$second" --confirm "$review"
bay absorb --file team --followers "$first" "$second" -n
bay absorb --file team --followers "$first" "$second" --confirm "$file_review"
```

Every requested Bay must qualify. A missing, duplicate, pinned, busy or
nonparticipating recipient blocks the selection instead of shrinking it.
Order doesn't matter. Even if the same Bays qualify, a registry-wide
review and an explicit list require different approvals. After admission
each activation is rechecked separately; a late failure doesn't roll back
another Bay. Check the listed UUIDs, destinations and exclusions.
The same managed `.txt` restrictions below apply. The file must also
still match its tracking grant and publication. Neither a single-Bay
approval nor a profile-group approval authorizes this operation. If the
source or eligible set changes, review again.

Individual settings previews also release the workspace before writing
to the terminal. At the adoption prompt another terminal can inspect,
rename or start the Bay. If the approved settings or the reviewed
proposal changed, cancel and review again. An active workspace must
be stopped before adoption. For new seed files the Review ID also
covers which destinations would actually be written. If a private file
appears or disappears and changes that list, preview again. Bay compares
the final installation plan with that list before starting the update,
even when the preview skipped every new seed because files already existed.
Bay checks the active lock, local preferences and applicable defaults
again before recording the settings change. A late mismatch requires
a new review. A single scoped profile or tracked-file update can still
use an explicitly retained defaults revision; full refresh and follower
batches require the current global file. Once an update is recorded,
use `bay config recover -n` to inspect an interruption rather than trying
to change the recorded proposal by editing the files.

**Are all followers on the same version?** Check **From** and **To**
under each eligible name and UUID. Two followers of the same channel
can start from different revisions. The summary counts eligible and
excluded Bays for that channel, including pinned copies in the excluded
count. Unrelated projects don't count. If none qualify, there is no
Review ID. Group approval covers only the eligible recipients.

If another terminal is publishing a profile, `[profiles_busy]` means Bay
could not read the catalog for that check. Wait for publication to finish
and preview again. A busy recipient during review is not an approval:
check the exclusions and requested UUIDs before confirming. Bay does
not wait for a publisher while reviewing the private home.
Catalog commands also refuse a conflicting reader or writer rather than
queueing behind it. A busy publication hasn't consumed the review.
Check the channel again before publishing. `profile list` and `resolve`
report a snapshot, not a reservation: another operator may publish
while your terminal is still displaying it.

**Find a retained version before rollback.** You don't need the original
dotfiles or a working project. In a private terminal:

```sh
bay profile revisions --channel daily
bay profile revisions --channel daily --after "$next_after"
bay profile diff --channel daily "$digest"
```

`diff` prefers the destination channel's retained copy for a bare digest.
To review a specific source in another channel, use
`bay profile diff --channel daily "team@$digest"`. This copies the
revision into review, not the source channel's trust or release authority.

`current` identifies the channel head. Each page checks up to 16 retained
revisions and reports their digests, file counts and whether they include
settings. `next_after: null` ends the list. This is **digest order**, not
a timeline or evidence that a revision was ever active or signed. A
fresh page can miss newly added digests before its cursor. A damaged head
or selected record stops the report. `diff` shows private content and
records a candidate; it doesn't move the channel. Review before publishing
(or signing a new release). Existing Bays still need adoption.
After offline kit recovery, `current: null` can coexist with retained
pins. Use the listed digest to review that channel's restored bytes.
The review alone does not create a head or restore signer trust.

**Who approved the current channel?** `bay profile revisions --channel team`
returns `signer: null` if there is no local signer policy. Otherwise compare
`signer.public_key` and `signer.minimum_sequence` to your independent trust
record. Before the first signed release, `signer.current_sequence` and
`current` are both null. A sequence applies only to the verified current
digest, never to the whole page. An unreadable or invalid signed head
blocks the report. A valid signature cannot prove that this registry has
seen the latest release; keep the last accepted sequence independently.

**Would an older version change this Bay?** Before `profile diff`, compare
a retained revision with a stopped Bay's approved copy, even if the Bay
is pinned or another channel also changed:

```sh
bay profile status --id demo --compare "daily@$digest"
```

`before` and `after` are `managed`, `seed` or `null` (destination absent).
For a destination present in both versions, check `content_changed` and
`source_changed` separately. `settings_changed` compares this profile's
declarations, not the effective settings after overrides. `setting_changes`
maps each affected field to `added`, `removed` or `changed`. For example,
`"entry.argv": "changed"` means the argument list differs, not that the
next Open will run a new command. An empty map means no declaration changed.
Use the Absorb preview to check workspace overrides. No file text,
source paths or setting values are shown. This does not inspect private
edits (`--files` checks managed copies), create a candidate, publish,
or change a pin. A digest alone or a moving channel name is refused.
If the workspace is renamed or reconfigured between selection and
inspection, run the comparison again against the intended UUID.

**Roll back just this Bay.** If the Bay follows a local `daily` channel, select a retained
revision by its full channel and digest. Verify its origin independently:
availability in the catalog is not proof of a signed release. Inspect
the settings and private file diff, especially startup files.

```sh
bay absorb --id demo --profile "daily@$digest" -n
bay absorb --id demo --profile "daily@$digest" --confirm "$review_id"
```

Only this Bay changes. Other profiles keep their approved revisions.
The channel does not move, and the Bay still follows it. If the head
changes during review, the exact selection still targets the requested
bytes. The head can be pending again as soon as you finish. Review
`bay absorb --id demo --profile daily -n` to return to it. To stay
on a fixed revision, change the profile reference in preferences and
review `bay config refresh -n` separately. Fixed profiles, `--file` and
follower batches do not accept this one-Bay rollback. Preserve diverged
managed files before retrying; this is not a project or home restore.

**Signed follower?** At enrollment and when updating, compare `Verified
release` in the preview with your
independent record: channel, exact digest, Ed25519 public key, release
sequence and configured minimum. Enrollment rechecks the release after
copying the project and before registration. If the channel changed,
review again; a prior enrollment token cannot approve re-signed bytes.
A batch prints the evidence for each
eligible recipient. A fixed pin has no signer claim. Both `--profile NAME`
and `--profile NAME@SHA256` must match the currently
verified signed release at preview and adoption. Re-signing the same
bytes at a higher sequence also needs fresh approval. A full `bay config
refresh` binds every signed channel the new preferences follow, including
unchanged content. A channel-qualified fixed pin (`NAME@SHA256` in the
preferences file) needs no live head. A bare digest relies on channel
discovery. If more than one published channel retains those bytes, even
as an older revision, select `NAME@SHA256` explicitly. Use a qualified
pin for offline recovery. To roll back a signed
channel, have the publisher sign the old bytes at a higher sequence and
import that release. If a restored kit has retained bytes but no active
channel, restore the channel separately or explicitly review a fixed pin
in settings. An explicit fixed pin is content approval, not signer trust.

**Lost a confirmation reply?** If Bay says **Profile change committed
but output failed**, don't repeat the operation. After Publish, Sign,
Import or a tracked Update, compare the reported digest with
`bay profile resolve @daily` (substitute your channel). Another operator
may since have advanced the head. After Track or Untrack, check
`bay profile watch --channel daily --once`. An unavailable source is
not evidence that tracking stopped. Neither check installs files.

The preview checks each home before listing it as eligible and releases
that workspace before printing its diff. If summary output fails before
admission, no follower changes. If output fails after updates start,
Bay still attempts the approved set. Check `bay config explain --id UUID`
for each recipient before a fresh preview. A missing line is not proof
that a file stayed unchanged.

Use the channel name, not a digest. Review the printed UUIDs, destinations, text and exclusions. This operation only updates existing managed `.txt` data mappings in stopped non-VM Drafts. Never use those files as programs. Startup files, changed settings, new destinations, seed files, diverged copies, pinned revisions and unrelated changes need separate review. A changed eligible set or revision invalidates confirmation. Each installation rechecks its own lock and managed files; a late failure is reported separately and does not roll back other completed recipients. Preview again before retrying.

```toml
[checkpoints]
frequency = "minimal"
retain = 3
interval_minutes = 0

[lifecycle]
on_detach = "keep"
on_empty = "stop"
idle_shutdown_minutes = 0
```

Minimal saves before normal stop. Manual disables that automatic trigger. Balanced adds pre-write captures; frequent also captures opening, reattachment and handoff. Optional overrides include `on_open`, `on_stop` and `on_handoff`. Use `retain = "all"` for unlimited history. Protected and pinned points are separate. Idle shutdown concerns empty runtimes, not a quiet detached build. Process Drafts share host memory and filesystem capacity; checkpoint retention is not a RAM limit.

For a microVM or full VM, `on_open` captures the cold files after the guest accepts its seed and before it receives write authority. A missing image or failed seed does not consume a rolling checkpoint slot. Reattaching to an already active disk is not another cold open.

**Verified-empty grace.** In `[lifecycle]`, set `empty_grace_seconds = 30` to wait 30 continuously observed empty seconds before automatic Stop. The standalone default is zero. The optional `empty_preset = "gentrix"` selects 600 seconds when no explicit duration was approved. It is a host setting, not a client override. Explicit seconds (including zero) take precedence. Only whole seconds from 0 to 31,536,000 are accepted. `on_empty = "keep"` disables this rule. A separate idle rule may still apply. VM providers reject nonzero grace.

**Which timer wins?** Start an empty Process Bay with a one-minute idle
timeout and the ten-minute Gentrix grace. If no workload ever starts,
the idle timeout can stop it after one minute. Once work has run,
`on_empty = "stop"` uses the full ten minutes after verified exit,
not the shorter idle timeout. With `on_empty = "keep"`, the one-minute
idle rule applies both before and after work. For no automatic Stop
while empty, select Keep **and** set `idle_shutdown_minutes = 0`.
Neither rule counts time while a detached workload is still running.

Press **i** in the library or type `settings` in the plain console to compare approved and proposed behavior after verified empty. `bay config explain --sources` reports `active_shutdown` and `candidate_shutdown`. A null `effective_seconds` means the empty rule is inactive, not immediate Stop. Check `inactive_reason`: `on_empty=keep` still allows a separate idle timeout; `guest_managed` means the host does not monitor the VM for empty workloads. A change to the preset alone cannot override an explicit duration. Review pending changes before adopting them; inspecting them never starts a countdown.

`bay plan` shows `lifecycle` with preset, source and effective delay. `bay terminals` includes `shutdown` with the run epoch, reason, remaining seconds or null, and interruption status. An empty `bay start` does not arm the empty rule. Closing a tab or detaching does not stop a quiet program. Only the last workload exiting and a verified empty workload cgroup start the countdown. New work cancels it. A long monitoring gap, detected suspend or unavailable occupancy evidence cancels automatic shutdown until fresh work. A failed pre-stop save leaves the supervisor available for repair and explicit Stop.

**Keep running for one more interval.** On Process, Container or gVisor,
read `shutdown.reason`, `remaining_seconds` and `countdown` in
`bay terminals --id "$id"`. To restart an active delay from now:

```sh
bay keep-running --id "$id" --confirm "$countdown"
```

In `bay -i` press **B** or choose **Keep running** from `:`. The review
shows the reason, time left when opened and length of the new interval.
The clock does not pause. Press **y** to reset or **Esc** to cancel. A
reset by another terminal invalidates the open review.

Use the countdown UUID, not the run epoch. A null countdown means there
is no delay to extend. Success returns the new shutdown report with a
different countdown. A duplicate request cannot extend it twice. Check
`bay terminals` again after a lost reply. This does not start a Bay,
change policy, add time to an expired deadline or prevent explicit Stop.
New work, a restart or an interrupted monitor invalidates the old UUID.

An unresolved transfer hold also cancels the countdown. Clearing the hold alone does not restart it. After the transfer is resolved, start fresh work or request an explicit Stop. A hold or unfinished settings update blocks new mode and barrier changes, renaming, changing the folder shortcut and changing exchange permissions. Bay treats a broken link at a hold location as unresolved, not as permission to proceed.

While a stopped Bay is held for transfer, you can still list and verify
settled checkpoints. Finish the transfer or interrupted settings adoption
before saving, changing pins or storage limits, resetting history, restoring
files or conversations, changing the selected entry or managing conversation
keys. This applies to both the CLI and History in `bay -i`. A hold arriving
during review blocks confirmation, even if you already have a review ID.
A read that needs to finish interrupted work must wait too. Trials cannot
start from or import into a held parent. Peer file delivery requires both
endpoints to be available. As with unresolved guest ownership, observing
a held endpoint during a peer exchange revokes outstanding offers. After
the transfer finishes, send a new offer and review it again.

On a running Process, OCI or gVisor Bay a hold blocks new writers,
reattaches, control requests and grants, scheduled saves, budget increases
and ordinary Stop. You can still inspect terminals, watch, decline a
request, detach or use emergency Stop without a checkpoint. Existing
writers are **not** frozen by the hold. Drain them separately before
moving data. A due timer can run after release; the idle countdown needs
fresh work to rearm.
If a handoff is refused, the current writer stays attached and can
decline the request. If a running `exec` finishes under a hold, its
edits remain but the automatic Stop checkpoint is refused. The adapter
records `lost` rather than replaying the command. Inspect the project
before deciding whether to run anything again.

If a reader holds history when a batch finishes, Bay reports a missed
Stop save instead of waiting with the workspace locked. Check the files,
then use `bay checkpoint` after the reader finishes. An adapter receipt
can say `lost` with exit code `0` and no checkpoint: the command finished,
but its recovery point did not. Reusing that operation ID returns the
same receipt, not another execution.
Bay attempts to flush the private Draft project even when the batch
cannot save. If that flush also fails, treat edits as potentially
volatile. A flush is not a checkpoint or a backup.

Finish a pending ownership transfer before refreshing settings or running `bay config recover`. A held follower is excluded from group approval. If that changes the recipient list after preview, Bay rejects the old group approval. Preview again and check the eligible UUIDs. A batch is not atomic: a hold that appears during activation can leave earlier recipients updated. Review the remaining recipients separately.

`bay -i` refreshes the local inventory on focus and every five seconds. It keeps your search and selection by ID, freezes confirmation details during review and blocks actions on stale or missing selections. Use **R** to refresh manually.

In the dashboard and History, a reported focus loss, resize or bracketed paste cancels a pending confirmation. Return to the terminal and review again. Bay also rechecks the terminal size when you press the confirmation key. Terminals that don't report focus changes or mark pasted text cannot distinguish those events from ordinary typing.

Wait for the approval prompt before responding. In line mode, Bay discards queued terminal input, including an unfinished line, before enrollment, settings review and adoption, pinned launcher entry, low-space save, history Reset, Apply, Absorb and Undo approvals. This does not distinguish a paste made after the prompt from typed input. Use the documented review IDs for noninteractive operations.

If an interrupted settings update or pending ownership transfer leaves a stopped workspace in an unknown state, finish that operation before starting it or exporting it. For settings, inspect `bay config recover -n`. A broken marker is not proof that recovery finished. Do not delete it to force a start.

**VM custody** means the guest may have newer files. It does not prove the VM is running. Bay withholds host Git and working-copy storage observations until custody ends. If Stop cannot read the custody record, preserve both copies and the record for recovery.

Before deleting a local retention override, run `bay config explain checkpoints.retain`. Under `lower_retention_next_save`, compare the current proposal (`candidate`) with removing the setting (`without_override`). Each reduction from the approved limit lists the expiring checkpoints, the subset with encrypted conversations and the byte budget. `null` means no reduction to preview, not that future saves can never expire points. If `without_override` reports an error, keep the override until you fix the missing or invalid inherited limit. A layer replacing the whole checkpoint section can remove the built-in count. Explanation does not adopt settings or expire checkpoints.

In **Settings** (`i` in the library or `settings` in plain mode), a proposed reduction of the rolling count shows how many checkpoints would expire on the next ordinary save, including how many contain encrypted conversations. No labels, checkpoint IDs or transcripts appear in this warning. A busy or unsettled history means **Expiry not checked**, not zero. Reopen Settings to refresh the estimate.

Before lowering `retain`, run `bay config refresh -n` in a private terminal or choose **review** on cold open. For each checkpoint at risk, Bay shows the ID, cause, workspace/host/paired coverage, encrypted conversation marker and any label. Labels are escaped, including `:` as `\x3a`. These points expire on the next ordinary save, not on adoption. Cancel and pin any you need. If the current policy disables new pins, make and verify an independent backup first. Changing the proposed policy does not enable pinning during review. If the list or byte budget changes, review again. A byte budget may remove additional rolling points once the size of the new save is known.

The review estimates the charge removed by **count alone**, subtracting
data still needed by Undo. It counts shared objects once, and only if
the last retained reference would expire. This is an upper bound on
encoded data retired from those points, not a prediction of free disk
space. A new checkpoint can reuse the objects or cost more than it
retires. Adopting the setting itself frees no space.

From the host, use `bay stop --checkpoint` or **C** in `bay -i` to request one stop checkpoint even under Manual. A successful explicit save appears as `cause: stop`, `reason: operator`, `explicit_stop: true`. It never adds a second manual point. A failed capture does not silently become a successful Stop. Repair unsupported files and retry. For a stopped Bay use `bay checkpoint` instead. Independent legacy VM registrations do not support this flag.

**Review before ending work.** Plain `bay stop` still acts immediately.
For an active host-managed Bay, preview instead from a second host shell:

```sh
bay stop -n
bay checkpoint list --pinned
# After reviewing, use the exact plan_id, including any colon.
bay stop --confirm "$plan_id"
```

`--dry-run` is the long form. The JSON names the workspace and shows
the primary terminal, viewers, extra shells and pending handoff that
Stop will end. Guest disks have no host terminal census (`terminals:
null`). `checkpoint: null` means no new point. Otherwise `expiring` lists
the IDs at risk by count, with encrypted conversations identified by
`expiring_sessions`. In a private terminal, check `expiring_details`
for the cause, label and file coverage of each ID. The **S**, **C** and
**c** reviews in `bay -i` also show these losses, oldest first. Page Down
to see the remaining entries. A byte budget can retire more after capture.
On a host-supervised terminal, pin anything important first and preview
again. To override Manual, put `--checkpoint` before `-n` and again before
`--confirm`. A changed review is refused, not silently replaced. This
checks the host run or guest disk and save policy, not the contents of
files that keep changing during review. A preview neither stops the
clock nor reserves disk space.

**Did Stop finish?** For Process, Container and gVisor, Bay sends Stop once to the selected run. If the connection breaks, Bay checks for that request’s completion receipt, a retired workload and the matching latest checkpoint when required. It never replays the save. **Already stopped by empty** means the last shell exited first: the ID shown belongs to automatic Stop, not your explicit request. **Stop unconfirmed** means Bay lacks proof. Check `bay status` and `bay checkpoint list --latest` before doing anything else. A checkpoint error with a still-running workspace is different: fix the cause and review a fresh Stop. A receipt describes a past operation, not edits made afterward.

**If the requesting terminal disappears**, use `terminals.run_epoch` from
the `bay stop NAME -n` review you confirmed. Save it alongside `plan_id`
before requesting Stop. This avoids accidentally recording the UUID of
a replacement supervisor in a separate lookup. For an unreviewed Stop
you need `shutdown.epoch` from `bay terminals NAME` while that run was
active. Older supervisors may omit the review field.

```sh
bay stop NAME --receipt RUN_UUID
```

This command only reads evidence. It never stops a replacement run.
The JSON names the workspace, settings generation, run, reason (`operator`,
`empty` or `idle`), whether `--checkpoint` was explicit and the checkpoint
ID (`null` when Stop made no save). This identifies the completed run,
not which operator requested it. Only one proof is kept. A new supervisor,
changed settings, emergency shutdown, missing operator ticket, disabled
timer reason or a newer save replacing the recorded Stop point prevents
confirmation. These are local consistency checks, not protection against
someone rewriting the host registry. A no-save receipt
makes no claim about file contents. Use `bay checkpoint verify POINT` to
check saved data separately.

On a cold microVM or Full VM Draft, both `bay stop` and `bay stop --checkpoint`
report **Already stopped** and exit nonzero without creating a point.
Use `bay checkpoint` to save stopped work. A retained guest disk after
emergency shutdown is different: it still owns the latest files. Finish
the guest Stop before trusting the host copy.

Guest Stop reviews in `bay -i` and `bay stop -n` apply to one private disk
and its current Bay admission. Another `open`, `shell`, `exec` or `start`
can invalidate the plan even if it reuses the same disk and saves nothing.
Review again after emergency shutdown or reopening for repair. If the host
cannot record invalidation, emergency shutdown still takes priority:
discard earlier approvals. This does not detect reboots initiated inside
the guest. Finish Stop with the same or newer Bay before downgrading;
older clients may not recognize an active disk's admission field.
Guest shutdown precedes capture:
a failed save can leave the guest off with its private disk retained.
**S** and **C** can preview a capture retry. They refuse a new preview
during unfinished setup, installation or final cleanup. Follow Next open
to finish those operations without authorizing a second save.

**Which copy owns my work?** Check `bay plan`, `bay status` or Next open
in `bay -i`. These read the custody record without booting a guest.

- `guest_workspace_busy`: wait and refresh. An active operation may be
  preparing the disk or saving it; don't start recovery while it runs.
- `retry_explicit_guest_capture`: plain `bay stop` retries the requested
  checkpoint. Reopening for repair clears that request. After repairing,
  use `bay stop --checkpoint` again, especially under Manual policy.
- `retry_guest_capture`: the guest disk is authoritative. Retry `bay stop`;
  reopen only if a guest file needs repair before capture can finish.
  For either capture retry, use `bay stop -n` or **S** to review the
  effect first. `capture_retry` explains what carries over. An explicit
  checkpoint requested before the failure is still included even under
  Manual. **C** or `bay stop --checkpoint -n` can request one if needed.
  Confirm with the same command and `--confirm PLAN_ID` instead of `-n`.
  Starting another capture or reopening the disk invalidates this review.
  After the directory swaps begin, use the finish instructions below.
- `finish_guest_stop`: the host may have installed only part of the tree.
  Use plain `bay stop`, not `--checkpoint`. Bay finishes the prior decision
  without making a second save. Opening is blocked until it finishes.
- `discard_incomplete_guest_seed`: an unfinished setup never took ownership.
  Plain Stop discards that temporary disk without saving over the host.
- `inspect_guest_custody`: Bay cannot verify ownership. Preserve the disk
  and registry. Do not delete the marker or edit the host copy.

In `bay -i`, **S** previews the configured Stop behavior, **C** requests one Stop checkpoint and **c** saves without stopping. The confirmation estimates which rolling checkpoint would expire by count, or shows the number and oldest ID when several would expire. Protected and pinned points do not count. A byte budget may expire more points. If a timer or another terminal changes the rolling history while you review it, Bay refuses the stale save or checkpointed Stop. Review again, or pin important points in History first.

### Actions and Resources

In scrollable read-only panels such as **?** (Keys) and **p** (Next open), wheel over the text or use **j/k**, arrows, Page Up/Down and Home/End. Clicking does not activate anything. **Esc** returns. Below 40×7, enlarge the pane to continue.

At 60 columns or wider, press **/** to search the panel, then
**n** or **N** for the next or previous matching row. Search wraps
around, ignores ASCII case and can span a soft line break. The notice
shows the matching row number from the top of the panel. **>** also
marks matching prose, but never prefixes a standalone `bay` command.
Copy all lines of a command, including trailing backslashes, and check
the workspace ID before running it in a host shell. Bay searches only
the text already prepared for this panel. It does not open a journal
or inspect hidden fields.

If your multiplexer hides window titles, use `bay status --id UUID --compact` in a trusted host pane for a one-line indicator such as `amber / Draft | process | detached`. `LIVE` means edits reach the original immediately. Add `--git` for a local observation, not a fetch. Bind the command to the UUID, not the mutable name, and treat the output as text, never a shell command. It doesn't attach a client, prove pane ownership or approve an operation.

**Keep a tab tied to an approved launch.** Reuse the exact selection
from `bay open --id UUID --expect OWNER GENERATION`:

```sh
bay status --id "$id" --expect "$owner" "$generation" --tab-label
bay status --id "$id" --expect "$owner" "$generation" --tab-label --short
bay status --id "$id" --expect "$owner" "$generation" --compact --git --json
```

Put the indicator flags last. A name, missing selection, owner mismatch
or different approved generation fails without printing a replacement
label. Clear a stale indicator and review the selection again. The pin
identifies settings, not a specific run, terminal or pane.

The text indicator adds `settings pending`, `settings unavailable` or
`settings interrupted` without showing the proposed values. Review
`bay config explain` before adopting changes. `check status` means the
runtime is unknown or a stopped exchange needs attention.
A profile publisher can temporarily make settings unavailable. Retry
after publication; Bay does not wait for the publisher, skip a layer or
adopt a partial set of revisions.
If a cold `bay` open needs that catalog, it refuses with `[profiles_busy]`
rather than risk missing a pending barrier change. Reattaching to an
existing run does not refresh its settings.

For a trusted status integration, `bay status --id UUID --compact --json` returns a schema-1 snapshot: `workspace_id`, generation, name, mode (`original` or `copy`), barrier, phase, settings review and attention. Unlike full status it excludes launch arguments, host paths, account references and the owner record. The name is still visible. `attention` flags unknown state, pending or unavailable settings, guest recovery or an exchange blocking a stopped workspace. It is not proof that Open will succeed.

During VM custody a normal active guest or a busy transition alone does not raise this alert. The desktop and `bay -i` Attention filter flag interrupted setup, capture, Stop or unreadable custody. Use Next open or full `bay status` for the recovery command. Compact output never carries a disk ID or recovery command.

`bay plan`, full and compact status, Next open and desktop snapshots
recheck the approved configuration and runtime phase after sampling.
If either differs, refresh rather than
combining an earlier stopped label with later observations. These checks
cannot detect a transition that starts and finishes between samples.

Adapter readers must require `workspace_status_guest_attention_v1` **alongside** `workspace_status_v1` or `workspace_status_git_v1` to include guest recovery in `attention`. Older readers keep their original attention rule and must check VM custody separately. Requiring the extra capability on an older server fails at handshake; it never enables Git.

Git is opt-in. With `--git`, check `git_state` before using `git`: only `observed` carries a report. `not_requested`, `guest_custody` and `unavailable` mean no observation, not a clean tree. Check `kind` before interpreting `dirty`, and use `ahead` and `behind` only for `tracking: "tracked"`. `source: "local"` uses local references. If guest custody changes during inspection, discard the failed snapshot and refresh. Recheck identity and freshness before acting; this snapshot does not authorize input or focus.

A trusted launcher with a dedicated terminal can pass `bay open --id UUID --expect OWNER GENERATION` as separate arguments. Use the owner from the original registry binding and the generation from the selected status observation. Do not rediscover them from the destination at launch. Review the name, full UUID, mode, barrier, network and entry in the terminal. Type `open` to resume or start with the already approved settings, or press Enter to cancel. This form does not offer to adopt pending preferences. Use ordinary `bay open` to review those. Renames, changed settings and a replaced workspace during review require a new selection. A label is never a launch instruction or proof that an existing pane belongs to you.

For Process, Container and gVisor the prompt distinguishes **Cold start**
from **Open in the existing run**. Check **Current** separately from the
default entry: another terminal may have opened a named preset or reached
a successor shell. If there is no primary, Open uses the default in that
run. An intervening start cannot turn cold approval into attachment. A
changed terminal census, Stop or replacement run invalidates a warm
review instead of starting another session. Refresh and review again.
Guest launchers retain their separate VM custody checks.

Bare `bay` and the dashboard follow the same rule once they enter cold
review. If another client starts the Bay while you consider **Preferences
changed**, pressing Enter for later will not attach you to that client's
terminal. Reopen to inspect the running session. A settings adoption
already committed before the launch race remains in effect.

For Process, Container and gVisor, `bay` and `bay open` without an ID
also check the folder choice again after a preferences prompt. If
another terminal changed the default to a different Bay, neither
**Later** nor **Adopt** opens it or the old choice. Inspect
`bay default --show` and reopen. Selecting a specific row or using
`--id UUID` does not follow folder defaults.

With Start signatures enabled, Bay also checks the implicit selection
after you sign, before forwarding the approval or admitting a batch.
Moving your working directory out of the binding while you sign stops
the launch. `bay open --entry shell` still follows the Open default;
`bay start`, `bay shell` and `bay exec` still need one unambiguous
binding or an explicit selection.

**Herdr 0.9.5 on Linux.** Start in the [trusted operator's own terminal and Herdr session](../operator-boundaries.md#before-opening-a-rust-bay-from-herdr). The socket check verifies the host UID, not the person at the keyboard. A separate tab cannot isolate an unrestricted agent under that same account. Supply the private socket and Herdr workspace ID (such as `w1`, **not** a Bay UUID). To choose Bays without typing their IDs:

```sh
bay -i --herdr-socket "$HERDR_SOCKET_PATH" --herdr-workspace "$HERDR_WORKSPACE_ID"
```

**Remember one trusted destination for this registry.** From your
trusted host terminal, review the absolute private socket, server pin
and Herdr workspace ID. Use a path and ID you verified yourself, not
a command supplied by a project. Replace `PLAN` with the preview's
`plan_id`. This approves the destination **only**.

```sh
bay herdr remember --socket "$socket" --workspace w1 -n
bay herdr remember --socket "$socket" --workspace w1 --confirm PLAN
bay herdr target
bay -i
```

Bay keeps a private `$BAY_HOME/herdr-target.json` outside the Draft.
No server discovery, launch, focus or terminal input on startup. The
dashboard checks the local socket without waiting for a reply. Explicit
Herdr, tmux or Zellij options override the preference for that invocation,
even if the requested server is unavailable. Plain mode ignores it.
`bay herdr target` shows the recorded destination and registry, **not**
a health check. Neither the shell's environment nor a project profile
selects a destination automatically.

A different registry, socket, boot, server process or executable can
invalidate the selection. Recreating the same workspace label doesn't
restore its ID. If Herdr is unavailable, keep using the other dashboard
actions. Inspect the actual server and tabs before repeating a failed
action. To change or renew trust, repeat **both** `remember` steps with
the current socket and workspace ID and reopen `bay -i`. Older reviews
expire even if you forget and save the same target again. Other open
dashboards must reopen to use the new preference. A server upgrade may
also invalidate existing pane registrations.

To clear the destination even when Herdr is offline:

```sh
bay herdr forget -n
bay herdr forget --confirm PLAN
```

This retains only a registry and revision marker. It doesn't stop tabs,
discard pane registrations or cancel requests already sent to Herdr.
Use `bay herdr target` after a lost reply.

A partial reply does not reset the wait: Bay allows up to three
seconds per Herdr request within a five-second exchange budget for
the action. Time spent reading a review before confirming doesn't use
that budget. A timeout is **not** proof nothing happened. Inspect the
server and existing tabs before sending another request.

Select a Bay, press **:** and search `herdr`. Check the displayed name, mode and target.

- **H · Open in Herdr** creates and focuses a new tab after review. The new tab still requires `open` to enter. Press Enter there to cancel without starting a workspace.
- **F · Focus existing pane** selects the last matching registered pane. It sends no keys and never creates a replacement. A registration is not proof the pane is still usable; Bay checks the pane on confirmation.
- **@ · Inspect registered pane** checks the selected server without moving focus or sending input. Use it after a lost reply before opening another tab. It shows the Bay UUID, generation, target and pane. The result is a snapshot, not a guarantee that Focus will succeed. Also available with tmux and Zellij. For Zellij the tab is the one recorded at creation, not a verified current pane location.
- Review the destination socket, Herdr workspace and, for Focus, tab and pane. Page Down through short reviews; **y** confirms only on the final page. Esc, resizing or losing focus cancels. After a server restart, reopen the dashboard with a newly trusted target.

**Alternative targets.** Choose exactly one private server at dashboard startup. For example, use the session ID `'$0'` literally, not the shell's `$0` or the tmux session name:

```sh
bay -i --tmux-socket "$private_tmux_socket" --tmux-session '$0'
bay -i --zellij-socket "$private_zellij_socket"
```

Search `tmux` or `Zellij` instead of `herdr`. **H** creates a tmux window or Zellij tab for separate `open` approval. **F** focuses the reviewed registration without entering text. The review shows the client executable and socket. Use `--mux-bin /absolute/trusted/client` for a client outside `/usr/bin`. This runs host code even to inspect the target; never select a project-provided binary. Use one attached client, an ungrouped tmux session or a dedicated Zellij server, and avoid simultaneous layout edits. Restart the dashboard if the socket or client changes.

Without a target the actions are disabled. A missing server doesn't prevent ordinary dashboard use. Plain mode remains read-only. The dashboard never chooses a server from ambient settings.

For a standalone launcher, take the UUID and generation from `bay status --compact --json --id NAME`, and the owner from `bay owner`. Review these values before passing them to an integration.

```sh
bay herdr new --socket "$HERDR_SOCKET_PATH" --workspace "$HERDR_WORKSPACE_ID" \
  --id "$id" --expect "$owner" "$generation"
bay herdr focus --socket "$HERDR_SOCKET_PATH" --workspace "$HERDR_WORKSPACE_ID" \
  --id "$id" --expect "$owner" "$generation"
```

`new` creates a fresh **tab** with a mode label. Inside it, check the Bay, mode, network and entry, then type `open` or press Enter to cancel. This is the same review as pinned `bay open`. No existing tab is replaced. `focus` selects the last registered **pane** for this workspace and Bay, even after a manual tab rename. Bay checks the server, launch arguments, tab, pane and terminal. A closed, moved, split or stale view can require another `new`; focus does not create a replacement. The [socket API](https://herdr.dev/tui/docs/socket-api/) does not offer an atomic compare-and-focus. Avoid rearranging tabs during focus; if the result is ambiguous, check the visible selection before typing.

**Closed the Herdr tab by mistake?** Check the selected pane first:
it may now be an unconfined host shell. If `bay status --compact --id "$id"`
says `detached`, use `bay herdr new` above. Review the new tab and type
`open` there. Inspect any unfinished input before continuing. Do not
start a second agent just because the old tab disappeared.
An unsent OMP or Pi prompt can still be editable on a warm reattach.
Wait for the editor itself: Pi can show a model name before its first-use
welcome screen. To skip the Radius offer, press **Esc** and wait for the
animation to finish. Do not count on recovering unsent text after Stop:
it is not a saved conversation turn.

Only opt in on a trusted local server with a private socket directory. No ambient session lookup, pane output inspection or command typing. No automatic server startup. Herdr controls the terminal and may persist its layout; a launch request or a focused tab does not prove that the user accepted or started a Bay. The [isolated rehearsal](../../scripts/rust-herdr.py) uses `pyte`, a disposable registry and a private Herdr server.

**Private rehearsal only.** Use an unprivileged test login and a dedicated
delegated scope. The runner checks host reserves, memory pressure and
scope limits before any Bay or Herdr command. A preflight block exits
**125**, including under a shell conditional. Stop there; it is neither
success nor permission to retry. After launch, errors are failures.
Reconcile any retained private lab before removal. Do not publish it.

```sh
systemd-run --user --scope -q -p Delegate=yes -p MemoryMax=10G \
  -p MemorySwapMax=0 -p TasksMax=2048 \
  python3 -IB scripts/rust-herdr.py --preferences --bay "$bay" --herdr "$herdr"
```

**Label-only alternative.** For a new Herdr tab, supply a name once at creation. This opens a labeled host tab, **not** a confined shell. Run `bay open --id UUID` there before starting an agent.

```sh
label=$(bay status --id "$id" --tab-label) &&
  herdr --session "$session" tab create --workspace "$workspace" --label "$label" --focus
```

`--tab-label` prints only the name and mode, for example `amber / Draft`. It does not contact Herdr or change an existing label. Manual renames stay yours. Treat this as a snapshot: after a Bay rename or mode change recheck `--compact`. In an existing pane use that indicator rather than replacing a borrowed label.

For narrow tabs or screen sharing, append `--short`. The host label puts
the writable mode first and replaces the name with eight UUID digits:
`LIVE 7fe52cde` or `Draft 7fe52cde`. This changes only the requested
text, not application titles or terminal output. Prefixes can collide.
Use the full UUID and approved generation for selection, never this label.

**Find a tab without switching to it.** Replace `new` or `focus` with
`inspect` and keep all target options. After a lost reply, do this
before opening anything else:

```sh
bay herdr inspect --socket "$HERDR_SOCKET_PATH" --workspace "$HERDR_WORKSPACE_ID" \
  --id "$id" --expect "$owner" "$generation"
bay tmux inspect --socket "$socket" --session '$0' --id "$id" --expect "$owner" "$generation"
bay zellij inspect --socket "$socket" --id "$id" --expect "$owner" "$generation"
```

The result names the Bay UUID and generation, pane and Herdr tab or
tmux window. Zellij reports **`registered_tab` only**: the tab at
creation, not a verified location (`pane_location: "unverified"`).
The presenter and original tab can both survive a pane move. Zellij’s
pane listing includes other terminals’ titles and commands, so Bay does
not request it. Check the layout yourself before focusing a moved pane.
Bay checks the latest saved registration against that server
without moving focus, sending keys or reading pane contents. This is
not proof of which request created the tab, current control or a running
agent. Missing or stale registration? Check the server manually: a tab
can exist even if registration failed. `new` requests another.

**tmux on Linux.** Opt in with an existing, trusted, ungrouped server session with one attached client. Use the absolute socket path in its private directory and numeric session ID (quote the `$`). In your intended tmux client, `tmux display-message -p '#{socket_path} #{session_id}'` shows both. Use a reviewed workspace UUID, registry owner and generation, not a window label.

```sh
bay tmux new --socket "$socket" --session '$0' --id "$id" --expect "$owner" "$generation"
bay tmux focus --socket "$socket" --session '$0' --id "$id" --expect "$owner" "$generation"
```

`new` adds a dedicated window. Its pane runs `bay open` directly and still requires you to type `open` there. Enter alone cancels. Focus is not launch approval. A failed request can leave a review window: inspect the session before creating another. No shell fallback or keystrokes from Bay. Manual label changes are preserved.

`focus` selects only the latest registered window for that socket, session and workspace. It cannot reattach a closed pane. Splitting, linking, replacing the pane, restarting tmux or changing the approved generation invalidates focus. After **Ctrl-]**, use `new` to review another attachment; closing a window is not Stop. Requires `/usr/bin/timeout` and `/usr/bin/tmux` or an explicit `--bin /trusted/path/to/tmux`. Only use a server and configuration you trust. The server controls the child environment and window hooks. The optional [private PTY drill](../../scripts/rust-tmux.py) uses a disposable socket, not your active server.

**Lost a window while typing?** Check `bay status --id "$id" --compact`.
If it says `detached`, use `bay tmux new` with the reviewed arguments
above. After `open`, check the workspace label and unfinished line
before pressing Enter. Do not paste the command again automatically.
A stopped Bay has no running shell input buffer to reattach to.

**Zellij 0.46.1 on Linux.** Use a dedicated local session with one interactive client. Zellij routes actions to the last person who typed. Use your intended client first, then pass the absolute path of that server's socket, **not** its display name. If you don't know the socket, use `bay open` in your existing pane instead of guessing.

```sh
bay zellij new --socket "$socket" --id "$id" --expect "$owner" "$generation"
bay zellij focus --socket "$socket" --id "$id" --expect "$owner" "$generation"
```

`new` opens a fresh single-pane tab for the same `open` review. `focus` requires the registered Bay process to still be alive. It checks tab metadata for other interactive clients, split or floating companions and synchronized input. Keep the session private: passive viewers can still see the screen. Zellij cannot lock the layout across these checks. Don't move panes or change clients during selection. Inspect the selected tab before typing, especially after an error. A restored layout cannot authorize a new entry. After closing, detaching or restarting, use `new`.

The adapter runs `/usr/bin/zellij` (or `--bin /trusted/path/to/zellij`) with `/usr/bin/timeout` and a temporary private directory containing a hard link to just the selected socket. This avoids normal CLI discovery of unrelated sessions. The socket directory must be private, writable and support hard links and file creation timestamps. Long Unix socket paths can prevent launch. No fallback to an ambient server. The [private PTY rehearsal](../../scripts/rust-zellij.py) covers two clients on the same and different tabs, input synchronization, duplicate labels, cancellation, detach and restart.

In `bay -i`, press **:** to search actions instead of memorizing shortcuts. Focus an action to see its effect. **Enter** uses the same permission checks and reviews as its shortcut; **Esc** cancels. On a short terminal, enlarge the pane before attempting a write.

Press **z** to inspect the selected workspace. `bay resources NAME` prints one observation; `bay resources NAME --json` is the versioned read-only form. Neither starts the workspace. A stopped Bay has no live scope. Unavailable or missing readings are not zero. A private-kernel guest isn't a Process scope.

- **Run** covers the supervised Linux cgroup, not a guessed sum of processes. CPU 100% means one core. **Host** CPU 100% means the whole machine. The first sample has no rates. Counter resets, gaps of two seconds or more and new runs require a fresh baseline. A historical reading keeps its original values. Equal or out-of-order timestamps cannot supply new CPU or I/O rates.
- While a `bay exec` or execution-adapter batch is running, `bay resources NAME` and a pinned `resources_v1` reader can observe its scope without opening a terminal. Look for a new run epoch, not an attachable primary. A batch can finish between requests. Counts are processes and threads, not a count of agents. The separate broker traffic panel covers terminal-supervised runs only.
- Charged RAM includes more than anonymous memory. File cache and swap are separate readings, not allocations to add to the charge. Local caps are not reservations. Parent scopes and host pressure can constrain an unlimited child. PSI shows the percentage of time at least one task stalled over the 10-second averaging window.
- Each active supervisor samples on request at most once per second across viewers. There is no background metrics task. The viewer keeps up to one minute of observations. **Left/Right** browse them, **j/k** scroll, **Space** freezes or resumes this view without pausing work. **R** asks for the latest reading. **Esc** returns. Suspended or unfocused views don't poll. A previous reading more than two seconds old is stale, not a live estimate.
- **t** toggles trends and values. Each column is one second, newest at the right of the full minute. Narrow panes follow the **^** cursor. `_` is measured zero; `?` means no reading. Levels 1–9 are relative to each row's own one-minute peak. Compare the numeric values, not levels across rows. **Left/Right** freeze and move through actual readings, skipping gaps. In `bay -i --plain`, type `resources` to request a single text reading without a timer.
- **p** compares CPU, RAM and I/O pressure for the run and host at the same cursor. Each sample is a 10-second moving average of time with at least one task stalled, not utilization. For example, high host CPU usage with little run CPU pressure means little observed waiting for CPU in this run. Compare percentages, not plot heights. **p** again returns to values; **t** goes directly to usage trends. Both keep the selected time.
- Below 50×8 the inspector stops sampling until it can display the readings again. Enlarge the pane to resume or press **Esc** to return. Freezing one view never suspends the workload or another viewer. When scrolling values, the first row keeps the selected sample's state and age visible. The age updates on redraw, not on a timer while frozen.
- The stream excludes commands, file paths, transcripts and destinations. It doesn't estimate reclaimable space or count total network traffic. Check storage separately on demand.

**Broker traffic:** press **b** in Resources, type `traffic` in the plain console or run `bay resources NAME --traffic [--json]`. This separate snapshot counts bytes the current broker read from and wrote to workspace sockets, including HTTP headers, incomplete requests and refusals. It does not measure Internet traffic, upstream delivery, model tokens or costs. No addresses, request text or account labels appear. Compare readings only within the same `run_epoch`. Two reads within a second may share a sample. Closing the panel does not reset the counters; a new run does. The panel takes a new reading even when the main chart is frozen.

A stopped workspace, network-off run, unsupported VM or unavailable supervisor has no observed totals. Only an `observed` result can report zero bytes. The regular `resources_v1` adapter remains unchanged.

**Work and recovery:** press **w** in Resources, type `recovery` in the plain console or run `bay resources NAME --recovery [--json]`. This is a fresh inspection, not a replay of the frozen chart. It shows primary control, viewers and attached vs total extra shells separately from the latest retained and protected checkpoint IDs. A detached primary can still be working. Checkpoint IDs come from the index, not a verification of every saved byte. Refresh the selection after moving or renaming a workspace.

**When will Bay check for changes?** Work and recovery shows the
checkpoint timer from the same supervisor observation as terminal counts.
A detached shell still counts. With no terminal, Bay waits even when the
clock reaches zero. **Due** does not mean saved. **Suspended** means
Stop cleanup needs attention. `checkpoint_timer` is null when no
compatible terminal supervisor was observed, not the same as **off**.
This is a snapshot; reopen the panel for a new reading.

**Is a command running without a terminal?** A separate `Batch controller
observed` line identifies the non-interactive run by UUID. In JSON,
`batch_run_epoch` can be present even when `terminals.occupancy.state`
is `unavailable`. There is no terminal to attach to. This confirms a
controller answered for the recorded scope, not that a command succeeded
or is still making progress. A null value means no batch was confirmed,
**not** that the workspace is idle. The report omits command arguments.

**Why did `bay exec` refuse to start?** `[workspace_busy]` means this
invocation did not launch. For a controlled primary use `bay watch --id UUID`
for output only. For a detached primary use **p** in `bay -i` to find
the exact rejoin command. Unlike Open it cannot start a replacement
if the run ends while you decide. If no primary exists, inspect
`bay terminals --id UUID` for other shells. Review `bay stop --id UUID -n`
before ending a supervised run. For a competing batch, wait for its
result and inspect `bay resources UUID --recovery` instead. Don't replay
an earlier command whose outcome is unknown. A lock by itself doesn't
identify a workload; wait and check `bay status --id UUID`.
If the controller's connection queue is full, resource readings may be
unavailable. That does not mean the command stopped or is safe to repeat.

**Does this machine still have my conversation key?** Check
`local_conversation_key` in that report. This local snapshot reads
metadata and identity or first-save records, never key contents. It can change
during a save. It is not recorded by `observe --recovery`.

| State | What to do |
| --- | --- |
| `not_recorded` | No local key or identity found. Normal before first use, but not proof that no encrypted checkpoints exist. |
| `present` / `rotated` | A key file and identity exist. Test the particular point with `bay checkpoint verify POINT --include-session --id NAME`. Keep previous keys after rotation. |
| `untracked` | A key file has no identity. Preserve it and authenticate an older point before adopting it. |
| `missing` | No installed key in recorded custody. Locate the independent backup before making changes. |
| `initial_pending` | First save unfinished. Check `session_issue` and retry a managed save. |
| `recovery_pending` | Review `checkpoint key recover` with the same backup. |
| `rotation_pending` | Keep both original backups and review `checkpoint key rotate` again, even if no local key remains. |
| `unavailable` | Inconsistent or inaccessible metadata. Preserve the registry and backups. Don't remove staging files. |

These states do not test file contents, read leases, backup copies,
fork ancestry or keys supplied only with `--key`. The presence of a file
never authorizes a change or proves a conversation can be decrypted.

**Will a backup fit?** Stop the workspace, pause any outside writers
and preview a new destination on the actual backup drive. Keep the key,
full archive, delta and base outside the registry, the selected project's
original folder and its current shortcut. This also applies to comparisons,
Reset backup evidence and migration backups. Use standalone regular files,
not symlinks or hard links. In a bound folder, do not
use `--out ./backup.bay`. Relative paths are resolved from your current
directory. Bay checks visible directory identities, not hidden mount
ancestors or other projects' folders. Choose independent storage.

```sh
bay export --id demo --key "$lab/key" --out "$lab/verified.bay" -n
bay export --id demo --key "$lab/key" --out "$lab/update.delta" \
  --base "$lab/previous.bay" --base-sha256 "$previous_pin" --dry-run
```

Compare `space.archive_bytes` with `space.full_bytes`. A delta can cost
more than a full copy and needs the exact base for recovery. For a delta,
check `base_sha256` against your saved receipt; `base_pinned` means you
supplied the matching pin. The preview reads the actual export contents,
verifies retained checkpoints and counts encrypted frame overhead. It
does not write an archive, repair pending work, or update Resources,
even with `--verify`. The byte count applies to the files measured, not
a later capture. `shortfall_bytes` includes 256 MiB of recommended
headroom above the output size. A positive shortfall is a warning, not
a failed command. Zero does not reserve space or test write permission,
quotas, inode availability or the physical cost of filesystem metadata.

**Can I undo an Apply from this backup? No.** Full, incremental and
group previews and receipts flag `excluded_host_exchange`. Look under
`review` for a group preview. Even if a checkpoint records the operation
ID, the host-side Apply, Absorb and exchange Undo receipts and the file
versions kept for reversing those writes stay with the source registry.
Keep the original and that registry if you still need `bay undo`.
Resolve pending exchanges there before retiring either one.

Checkpoint Restore and its Undo are separate: portable local history
can help you recover file contents, but a fork gets inherited history,
not permission to write the original. Matching a backup before
`bay checkpoint reset` does not back up the exchange journal or
prove that a host write can be reversed. `--backup-set` lists media
dependencies only. Bare `bay verify` reports inventory; add `--receipt`
for the digest and exclusion notice.

To record a full backup of a stopped Process workspace (Draft or Live), use a new output path:

```sh
bay export --id demo --key "$lab/key" --out "$lab/verified.bay" --verify
bay resources demo --recovery
bay verify --key "$lab/key" --sha256 "$backup_sha256" "$lab/verified.bay"
```

For the last command set `backup_sha256` to the digest saved independently from the first command. `--verify` reads back the published archive and authenticates the workspace ID before saving a local receipt. The receipt contains the UUID, configuration generation, verification time and ciphertext digest, not the path or key. Only another successfully recorded `--verify` replaces it. No receipt does not mean no backup. Plain exports, deltas, group archives, migrations and standalone verification do not update it. A fork starts without it.

**A receipt is historical.** It does not prove a copy still exists, includes subsequent edits, is stored independently or has passed a restore drill. If recording fails after publication, keep the archive and run `bay verify --receipt` before relying on it.

Keep the recovery key available and unchanged until the command finishes.
For full and incremental workspace exports, Combine, group backups, rotation
and settings kits, Bay checks the output key again before publishing and
after publication, including any final readback. If it disappears or no
longer matches before publication, Bay leaves the destination unused. If
the warning says **published**, do not overwrite the file. Keep the source,
restore access to the original output key and check the archive. Use
`bay verify --receipt` for a full backup, Combine with the exact base for a
delta, or `bay kit verify` for settings. A failed `export --verify` readback
leaves the previous local receipt in place. A failed rollback archive check
does not authorize a migration.

**Would another full export contain the same data?** Stop the Bay and
pause outside editors, including host writers for Live. Use your independently
saved ciphertext digest, not a new hash computed from the file under review.

```sh
bay export --id demo --compare "$lab/verified.bay" --key "$lab/key" --sha256 "$backup_sha256"
```

`comparison: matched` means the full export stream matched during this
walk: Draft copy or Live original (including Git state), private home,
exported settings and history. Even permissions and modification times
can matter. A changed file can fail this check while the checkpoint index
still matches. There is no extraction, new archive or new local receipt.
Only the normal full workspace export scope counts, not external tools,
host credentials or the original folder behind a Draft. Use `bay verify`
to check the archive independently if comparison fails. This is not an
atomic snapshot, a restore test or permission to discard the source.

**Has checkpoint history changed?** In `bay -i` press **z**, then **w**. `bay resources demo --recovery --json` reports `index_matches_export`. `false` means the committed index differs from the one verified at export. Even changing a pin, budget or Undo receipt can change the index. `true` compares the index only: unsaved work, private home edits, configuration changes and a missing backup file can all go unnoticed. `null` means no comparison, including older receipts, an interrupted capture, a busy history or a receipt replaced during inspection. New local receipts use schema 2 with `index_sha256`; the archive format has not changed.

Press **s** inside Resources, type `storage` in the line console or run `bay resources NAME --storage [--json]` for a separate, on-demand metadata walk. Compare the project (original in Live, private copy in Draft), private home, history directory and **whole registry's** shared tool store. `retained_trials` lists this parent's retained Trial directories by UUID, including expired attempts, with their own apparent and allocated sizes. These include generated work, home, history and metadata, not the promoted Draft or retired cleanup. An empty list means none retained; `null` means the inventory could not be confirmed. No names or contents in the report. Apparent bytes count lengths including directories and links; allocated bytes use filesystem blocks. Hard links count once within a row. Reflinks and other shared blocks can appear in several places, so don't add rows or treat them as reclaimable. `bay checkpoint usage` answers the different question of how much counts against retention.

These are estimates, not snapshots. Active writes can race the walk. Missing metadata, inaccessible folders, nested mounts, a changing directory, depth 256 or more than a million entries can make a row unavailable (`null`). Bay does not follow symlinks or start a guest. While a VM holds the workspace, host project and home estimates are withheld. Registry free space and inode warnings refer to the host filesystem, not the guest. Nothing is deleted.

**Why didn't deleting a file free space?** `Project available` (`project_filesystem` in JSON) reads the filesystem through the approved project directory. Live requires the registry mount; these readings normally measure the same shared space at different instants. Never add them. An inaccessible descendant can hide the size of a tree without hiding its filesystem capacity. An unavailable root reports unknown, not a registry estimate. When a file disappears from the next walk, an open handle can still keep its blocks allocated until closed. Snapshots and shared blocks can also keep space in use.

**Esc** cancels the console scan between metadata batches; changing focus or resizing also cancels. For a checkpoint write Bay needs the rounded allocation **plus** a 1 MiB reserve and at least four free inodes where inode counts are available. The low-space warning comes earlier, below 256 MiB or 256 free inodes.

**Why is charged memory `?` on Linux?** A regular delegated shell often has no memory controller enabled for its children. From a trusted, unprivileged interactive login, run `scripts/bay-delegate "$SHELL"` to start a new accounting-enabled host shell, then launch Bay there. Or run `scripts/bay-delegate "$cli" open NAME`. This requires systemd user scopes, writable cgroup v2 delegation and the memory controller. It does not give the agent your host shell or credentials.

The launcher creates a **new sibling user scope**, not a child of your old shell's scope. Limits on the old scope do not follow it. Do not use it from a restricted service, inside a benchmark or around a guarded qualification script. Apply any shared budget at the common parent of `bay-control` and `bay-work`, never just the controller leaf. The launcher moves only its own process into the control leaf. Workspaces started there use separate child cgroups under `bay-work` without setting fixed per-workspace limits. Detached supervisors can outlive the shell. Reattaching doesn't move an existing run. Stop it explicitly before changing its accounting environment.

**One optional RAM limit for several Bays.** Start one trusted shell
with `scripts/bay-delegate --memory-max 4G -- "$SHELL"`. Start each
Process Bay from **that shell**. You can detach with Ctrl-] between
opens. All those new runs, their descendants, the shell and controllers
share the same 4 GiB `memory.max`. Bay doesn't divide it into per-project
allowances or reserve it up front. The launcher checks the installed
limit before running the command. Use a positive integer with `M` (MiB)
or `G` (GiB), up to seven digits, and keep `--` before the command.

Without the option the launcher sets no RAM limit. Existing runs, other
launcher invocations and unrelated tabs are **not** pooled. The per-run
Resources view can show no local cap even under this shared limit. Swap
is separate and ancestor limits still apply. Leave headroom: exhausting
a hard limit can kill a process, including a controller, **without** a
Stop checkpoint. Save work before memory-intensive jobs. This is not a
replacement for the fleet admission guard.

Check `bay resources NAME --shared --json`, type `shared` in the plain
console, or press **m** in Resources (**z**). This reads **now**, even
when the trend cursor is frozen. Matching `pool_id` values mean the same
scope: count its `memory_bytes` only once. `memory_limit_bytes` is
`{"value":4294967296}` for 4 GiB or `"unlimited"` for no local ceiling
on that pool. The charge includes the shell, controllers and other work
in the scope. A stopped run has no current pool. Ordinary launches or
unverified counters report unavailable, not unlimited. The readout
doesn't expose cgroup paths, other project names or process IDs.

**Did the shared scope hit memory pressure?** `memory_events` reports
Linux `memory.events` totals for this pool, including descendants.
`max` counts attempts to exceed the hard limit, `oom` counts out-of-memory
events and `oom_kill` counts processes killed by an OOM killer. A hit
can trigger reclaim without a kill. A kill can come from wider host
pressure. Compare snapshots of the same pool, not different launches.
These numbers do not identify a victim or prove a particular Stop failed.
Null means no verified event counts. For example, `memory_localevents`
excludes children, so Bay keeps the charge and limit but omits counts.
No load is generated to test them.

## Live Mode — Original Workspace

Choose this only when edits **and deletions** should immediately reach the host folder. Use a separate project, not a source already enrolled as a Draft.

```sh
mkdir -m 700 "$lab/direct"
bay enroll direct --from "$lab/direct" --live --quiesced -n
bay enroll direct --from "$lab/direct" --live --quiesced --yes
bay open direct
```

Linux Process only, offline. Use an ordinary operator-owned `0700` directory on the registry mount with a trusted parent. The original cannot overlap another enrolled source. Keep external writers stopped; Bay's advisory lock cannot stop an editor. The private home, controller and history stay separate. Beginning must be durable before entry. There is no Apply or Absorb: writes are already on the host.

Stop from another host terminal with `bay stop direct`. Preview `bay restore --id direct origin -n` before confirming. Restore exchanges the entire original directory, not just tracked files. Reopen your editor and `cd` into the path again. A manually substituted folder is not an approved target even if the contents match.

**Keep Git administration unchanged.** A commit, staging or even a Git
index refresh can make full Live Restore and Undo unavailable. Stop all
writers. Use `bay restore POINT --path FILE -n` for ordinary files or
`bay checkpoint extract POINT --out NEW_DIRECTORY` for private inspection.
There is no override to replace host Git administration.

### Switch where edits land

`bay mode` changes a stopped Process workspace, not its barrier or UUID. The approved source and folder binding must be the same private directory. Stop all other writers, withdraw grants, remove peer channels and finish pending transfers first. Supply a separate recovery key and new archive path outside the project and registry. Each switch verifies a full encrypted backup **before** any configured migration checkpoint can expire older saves.

Disable any recurring Git upload first, **even if paused**. Use
`bay wip status --id UUID` and `bay wip unschedule --id UUID --policy POLICY_UUID`.
Neither `mode` nor `migrate` carries this permission to the new workspace
layout. Review a new policy separately if needed.

For both `mode` and `migrate`, use a standalone private key and a new file in an operator-controlled backup directory. Keep both outside the source, bound folder and Bay registry. Replacing the directory or rewriting the key, even at the same path, requires a fresh preview. If a backup was already written before a change was detected, keep it for inspection and choose a different output for the retry.

```sh
bay mode draft --id direct --quiesced --allow-exchange --key "$keys/key" --out "$disk/live.bay" -n
bay mode draft --id direct --quiesced --allow-exchange --key "$keys/key" --out "$disk/live.bay" --confirm PLAN
```

**Live Mode — Original Workspace → Draft Mode — Copy Workspace** copies the original once, including ignored files and Git administration. Allow space for a complete independent copy. Omit `--allow-exchange` to keep the new Draft private. Including it establishes a fresh comparison base; Apply and Absorb still require their own reviews.

```sh
bay mode live --id direct --quiesced --key "$keys/key" --out "$disk/draft.bay" -n
bay mode live --id direct --quiesced --key "$keys/key" --out "$disk/draft.bay" --confirm PLAN --approve-live LIVE_ID
```

**Draft Mode — Copy Workspace → Live Mode — Original Workspace** requires matching content, links, permissions and Git metadata. Resolve differences first. The original keeps its own timestamps. Read the absolute path and `approve_live` ID: on the next open, the configured entry and its descendants can change the host folder immediately. The switch itself does not Apply. It retires the matching private project and archives prior exchange receipts. Subsequent in-place Restore affects the original. Both switches leave the Bay stopped, network off, with its private home and history. To reverse direction, repeat the other review with a fresh backup.

## Recover without handing over permissions

For an encrypted archive, keep the key **away from** the archive and project. Test recovery outside the registry:

```sh
bay keygen "$lab/key"
bay export --key "$lab/key" --out "$lab/demo.bay"
bay verify --key "$lab/key" "$lab/demo.bay"
bay import --key "$lab/key" --out "$lab/recovered" "$lab/demo.bay"
```

Import produces inert files, not a running clone or fresh authorization. Review those files before using them. Do not expect credentials or active grants to transfer.

**Lost the backup receipt?** `bay verify --receipt --key "$lab/key" "$lab/demo.bay"` returns `verified` and `backup_sha256` after authenticating the complete archive. Save the digest separately. This identifies the bytes you have now, not whether they are the latest or the ones you originally approved. Supply `--sha256` from an independent record if available. Without `--receipt`, Verify prints the inventory alone.

**Encrypted registry on Linux (opt-in).** For a new registry, use a private forward-mode [gocryptfs](https://github.com/rfjakob/gocryptfs) v2 filesystem with its default encrypted names. Install `gocryptfs` and FUSE 3 from your distribution. Keep the unlock passphrase in a separate password manager. The following paths are dedicated siblings in a trusted host directory, outside every project. Use a fresh location and absolute paths.

```sh
umask 077
export BAY_HOME="$HOME/work.bay-vault"
mkdir -m 700 "$BAY_HOME" "$BAY_HOME.cipher"
gocryptfs -q -init "$BAY_HOME.cipher"       # once; keep recovery material separate
gocryptfs -q "$BAY_HOME.cipher" "$BAY_HOME"
bay init --encrypted
bay registry storage
```

The reserved `.bay-vault` suffix makes even plain `bay init` refuse an unmounted directory. Set the same `BAY_HOME` in every host terminal. Do not use the backing directory as a project, change the mount name, use `-allow_other`, plaintext filenames, a different config path, mount aliases or nested mounts. `bay registry storage` reports the required provider (`null` means Bay does not require one). This checks mount identity and the default config, not the integrity of a malicious provider or privileged host.

Stop all work and exit Bay clients before locking. Never force or lazily detach the mount. Repeat only the mount command to unlock. Change the password while unmounted:

```sh
fusermount3 -u "$BAY_HOME"
gocryptfs -q -passwd "$BAY_HOME.cipher"
```

Password changes rewrap the filesystem key; they do not revoke old configuration copies or replace the data key. For an independent data key, create a fresh vault and use verified encrypted exports and reviewed forks. Never move a live registry or delete an old copy to test recovery. Copy the **entire unmounted** `.cipher` directory, including hidden files and configuration, for offline recovery. Test only in isolation with the source unavailable: a copy duplicates authority, not a second authorized writer.

The filesystem protects files, names, history, undo data and indexes under the registry while locked. It does not hide sizes or timing, prevent rollback, protect an unlocked registry from the host user, encrypt external Live folders or cover external logs, temporary files or backups. Session encryption remains separate. This is not an in-place converter. Evaluate the provider on the intended host before use.

**If Bay reports “Output published but path or durability uncertain”**
after writing a key or backup file, do not discard the source, replace
the key or assume the destination is absent. Check the destination
directory and disk first. Verify full archives with `bay verify --receipt`
and keep a known-good copy until a fresh backup and restore succeed.
A readable file does not prove it survived a power loss.

**Why did a readable archive fail verification?** `verify --receipt`,
`verify --sha256` and `combine --compare` recheck the recovery key and
the full archive path before reporting the digest or pin match. Use a
stable, single-link file. If the archive has multiple hard links, make a
separate regular copy and verify that copy against your independent pin.
Do not remove the original to make a check pass.

Keep the recovery key and single-link archive in place until `import`,
`fork` or `group fork` finishes. Bay rechecks key bytes and archive
identity before releasing staged files, and again when preparing to
publish a fork. Even an identical replacement archive is a different
input. If the media changed, verify the intended copy against your
independent digest and preview again.

**Rotate a recovery key without restoring the project.** Work offline with a full workspace or group backup. Generate a separate recovery key, then write a new archive:

```sh
bay keygen "$keys/next"
bay rekey --receipt --key "$keys/old" --new-key "$keys/next" --sha256 "$backup_sha256" --out "$disk/rotated.bay" "$disk/original.bay"
bay verify --receipt --key "$keys/next" --sha256 "$rotated_sha256" "$disk/rotated.bay"
# Use the new receipt's backup_sha256, not the old ciphertext digest.
bay import --key "$keys/next" --sha256 "$rotated_sha256" --out "$disk/recovery-test" "$disk/rotated.bay"
```

Bay authenticates the input and checks the new encrypted inventory before publishing. Rekey does not extract a plaintext directory, touch a registry, replace the old archive or delete either key. Old copies still open with the old key. Check a separate recovery before retiring them. Combine any deltas with the original base and key first. Transfer receipts, VM handoffs and loose sealed inputs are not converted. This does not encrypt the working directory or local checkpoint store.

`--sha256` pins the input. `--receipt` returns `verified` and the
**new** `backup_sha256` for individual and group archives. Bay rehashes
the published ciphertext against the verified readback before printing
the receipt. Store that pin separately as `rotated_sha256`.
Without `--receipt` you get only the inventory. If output fails after
publication, keep both archives and keys. A matching list of projects
could describe an older snapshot. Use the original's separately saved pin:

```sh
bay verify --receipt --key "$keys/next" --rekeyed-from "$disk/original.bay" \
  --source-key "$keys/old" --source-sha256 "$backup_sha256" "$disk/rotated.bay"
```

This reads both archives without staging files or opening a registry.
It returns the new receipt only if both inventories authenticate and the
entire archived payload matches, including metadata. Add `--sha256`
to check an existing **new** pin too. This proves equivalent contents,
not which invocation wrote them or whether they survived a power loss.
Do not rotate again just to recover a receipt.

**Resume a local copy of a full encrypted backup.** Use an absolute, new output path in a private directory. Each invocation verifies the source; only missing ciphertext is copied. Use the returned `transfer_id` to resume with the same source, key and destination.

```sh
bay transfer --key "$lab/key" --out "$lab/second.bay" --max-chunks 5 --dry-run "$lab/demo.bay"
bay transfer --key "$lab/key" --out "$lab/second.bay" --max-chunks 5 "$lab/demo.bay"
bay transfer --key "$lab/key" --out "$lab/second.bay" --resume TRANSFER_ID --inspect "$lab/demo.bay"
bay transfer --key "$lab/key" --out "$lab/second.bay" --resume TRANSFER_ID "$lab/demo.bay"
bay verify --key "$lab/key" "$lab/second.bay"
```

**Keep the same copy across shells and host clients.** A transfer UUID
alone can identify two different copies in different directories.
When creating a journal, Bay prints `--resume ID --inspect --expect-journal DIGEST`
on standard error before copying payload bytes. Save that line. If the
first JSON reply is lost, repeat the original paths, key and archive pin
with those flags **instead of** the write options. This checks the original
journal without advancing it. If you have no saved digest, the following
lookup establishes trust in the journal **currently** at that location;
it cannot prove that a previous journal was never replaced:

```sh
bay transfer --key "$key" --out "$dest" --resume "$transfer_id" --journal-id "$archive"
bay transfer --key "$key" --out "$dest" --resume "$transfer_id" --expect-journal "$journal_id" --inspect "$archive"
```

Repeat the original `--sha256` if used. `--journal-id` reads the sealed
manifest without verifying payload progress or publishing. It returns
the same ID as `Client::bind_transfer_journal`. Keep `--expect-journal`
on later Resume, Repair, Cancel, preview and publication commands. It
checks identity under the transfer lock, not progress, damaged ranges
or write limits. Keep any operation-specific review pin too. If the ID
changes, check the original location rather than accepting the new ID.

**Preview a new encrypted copy** with `--dry-run` (`-n`). Bay authenticates
the entire archive, checks the new output path and reports `backup_sha256`,
`total_bytes`, `total_chunks` and the first invocation's `invocation_bytes`.
With a rate limit, `minimum_write_ms` excludes verification and disk delays.
`shortfall_bytes` includes the full copy, its encrypted journal manifest
(`manifest_bytes`) and the 256 MiB reserve even for a bounded first step.
Check `shortfall_inodes` separately. Begin requires seven free inodes
(`required_inodes`): the journal directory, manifest, payload and four
spare. A known shortfall blocks creation. When the filesystem reports no
fixed inode total, `available_inodes` and `shortfall_inodes` are null,
not zero. Resume reuses the journal. Zero shortfall does not reserve
space or account for rounding, metadata, quotas or permissions. `same_filesystem`
is not a test of backup independence. No journal, ID or output is created.
Use an independently saved `--sha256` to identify the intended backup.
For existing transfers use `--resume ID --inspect` to read current progress,
or `--resume ID -n` to preview the next step with the same limits you
intend to use. For example:

```sh
bay transfer --key "$lab/key" --out "$lab/second.bay" --resume TRANSFER_ID -n --max-chunks 2 "$lab/demo.bay"
```

`resume_preview` separates verified `current` progress from proposed
`invocation_bytes`. A matched partial chunk reduces the write estimate,
not the verified count. `remaining_growth_bytes` covers the entire
remaining payload, excluding the journal already on disk. `shortfall_bytes`
checks that growth plus reserve when a step is allowed. `would_publish`
means the step reaches publication **if successful**, even with zero
writes for an already staged file. A completed copy or exhausted ceiling
does not publish. Cancellation returns its existing status. The preview
does not repair, copy or publish. Repeat any original `--sha256` pin.

`--max-chunks` counts additional 1 MiB chunks. `--bytes-per-second 4194304` limits new ciphertext writes to 4 MiB/s for this invocation, not reads, verification, metadata or other transfers. Repeat the flag to keep the limit on resume. Omit it for unrestricted copying.

**Prevent a repeated step from copying another batch.** Save `resume_id`
from the preview, then repeat the same options with `--expect-resume`:

```sh
bay transfer --key "$key" --out "$dest" --resume "$transfer_id" --max-chunks 2 -n "$archive"
bay transfer --key "$key" --out "$dest" --resume "$transfer_id" --max-chunks 2 --expect-resume "$resume_id" "$archive"
```

The comparison runs under the transfer lock. It binds the source and output,
journal generation, staged file (including any torn tail), copy limits,
rate, Stage-only and Publish-only. It does not lock in available space or
replace `--sha256`. If another copy advances, cancellation starts, or
publication succeeds before the reply arrives, the old review refuses.
Inspect before deciding whether to preview again. A no-op need not change
the review. Repair and Cancel have their own reviews. Completed transfers
do not issue new Resume IDs.

**Verify all bytes but hold publication.** Add `--stage-only` to the
copy, Resume or Repair. This works even for a one-chunk archive. Look
for `paused` if chunks remain or `staged` when the full archive has been
verified inside the private journal. No destination file is created.
Keep the source and journal. Use `--publish-only` to verify the whole
stage again and publish without permission to fill gaps. Inspect and Cancel
are separate commands. An already published copy still reports `complete`.

```sh
bay transfer --key "$key" --out "$dest" --sha256 "$pin" --stage-only "$archive"
bay transfer --key "$key" --out "$dest" --sha256 "$pin" --resume "$transfer_id" --publish-only -n "$archive"
bay transfer --key "$key" --out "$dest" --sha256 "$pin" --resume "$transfer_id" --publish-only "$archive"
```

Check `would_publish` on new, resumed and repair previews. The hold
applies to **this invocation**, not to the journal or other operators.
Repeat `--stage-only` on every step that must not publish.

`--publish-only` requires Resume and accepts no copy limits, Repair,
Stage-only, Inspect or Cancel flags. A short or damaged file fails even
after a successful preview. An unrelated destination is never replaced.
A retry verifies an existing publication or reports a cancelled copy
without reviving it. Ordinary Resume, unlike Publish-only, can finish
an interrupted copy by writing missing bytes.

**Lost progress output?** Keep the journal and use the ID from stderr
or the UUID you saved before Begin. Repeat only the same paths, key and
original digest pin with `--resume ID --inspect`. Do not include a write
limit or Cancel for this check. Inspect can confirm publication without
authorizing more writes. If durability is uncertain, preserve the source
and verify the destination before relying on it.

**Retry without extending the copy.** Use `--through-chunk 5` instead of `--max-chunks 5` for an absolute ceiling. Repeating Resume with the same ceiling rechecks the first five chunks without copying a sixth. Raise the ceiling to continue, or omit it to finish. A lower ceiling never removes earlier progress. A partially written chunk counts only after verification, and a fully staged file needs a ceiling covering its final chunk to publish. Repeat the ceiling on every invocation; it is not a persistent quota. You can combine it with the rate limit, not with Inspect, Repair or Cancel.

If a launcher might lose the **first** response, generate and persist a fresh UUID before starting and pass `--begin UUID`. Retry with the same UUID, key, archive and output. Once the journal exists, repeating Begin only inspects it, even if the first call paused. IDs are scoped to the destination directory, not a global registry. Use `--resume UUID` to continue copying.

Begin can create and publish a new copy. It refuses `--inspect`,
`--repair`, `--cancel` and `--publish-only`; use `--resume ID` for
those operations on an existing transfer.

When you have a separately retained backup receipt, include `--sha256` **from the first call**. Repeat the same pin on Begin, Resume, Inspect, Repair, Cancel and the adapter launcher. A missing or different pin cannot resume a pinned journal. A journal started without one cannot be upgraded in place.

```sh
bay transfer --key "$lab/key" --out "$lab/copy.bay" --sha256 "$backup_sha256" --max-chunks 1 "$lab/demo.bay"
bay transfer --key "$lab/key" --out "$lab/copy.bay" --sha256 "$backup_sha256" --resume TRANSFER_ID --cancel -n "$lab/demo.bay"
bay transfer --key "$lab/key" --out "$lab/copy.bay" --sha256 "$backup_sha256" --resume TRANSFER_ID --cancel "$lab/demo.bay"
```

**Cancel** retires an unpublished copy and frees its staged ciphertext. Wait for an active invocation to pause or exit first. The source and published backups stay intact. Keep the small private journal: a repeated Begin or Resume reports `cancelled` rather than restarting. Use a new ID to start over. If interrupted after retirement but before space is released, `cancelling` means repeat `--cancel` with the same inputs. Neither state counts retired bytes as verified progress. After publication, Cancel verifies and reports `complete` instead. Cancellation does not revoke ownership or stop a workspace.

Ordinary Resume refuses corrupt chunks. To explicitly replace bad **staging** bytes, repeat Resume with `--repair` instead of `--max-chunks` or `--inspect`. Bay authenticates the pinned manifest, verifies replacement chunks against it and completes the copy. It never repairs a published destination. `repaired_bytes` counts rewritten bytes within `copied_bytes`; `reused_tail_bytes` counts a matching torn prefix within `reused_bytes` only after the whole chunk verifies. Both fields are omitted when zero. A changed source or damaged manifest requires independent recovery.

**Check what Cancel would discard.** `--resume ID --cancel -n` reports
`cancel_preview` without retiring or truncating the staging file.
`staged_bytes` includes damaged and partial bytes, not verified progress.
`allocated_bytes` measures the file's allocated blocks, not guaranteed
free space after cancellation. `already_retired: true` means the retirement
rename happened; nonzero staged bytes still need cleanup. Preview waits
for pending writes and retirement to sync before reporting. A published
archive is verified instead. A damaged publication fails. As with Cancel,
keep the original source, paths, key and any digest pin available.

**Cancel only what you reviewed.** Copy `cancel_id` from the preview
and add `--expect-cancel "$cancel_id"` to the same Cancel command without
`-n`. This optional check binds the transfer, paths, staged file and
manifest identities, change times, length, allocated blocks and retirement
state. It does not verify damaged contents. If another client resumed or
retired the copy, inspect it and preview again before discarding more data.
After a lost reply use `--inspect`; never drop the pin as an automatic retry.
A published destination still returns verified `complete` without deleting it.

**Estimate a repair first.** Add `-n` to `--resume ID --repair` with
the original paths and pin. `repair_preview` authenticates replacement
chunks without rewriting staging or publishing. `staged_bytes` is a
length, not verified progress. `repair_bytes` counts staged bytes to
overwrite, including any mismatched partial tail. Add `remaining_growth_bytes`
to get `invocation_bytes`. For both preview and repair, Bay budgets
the full write count plus reserve. Damaged ranges may need fresh blocks
even when the staged file is already full-length (sparse or copy-on-write
storage). Matching staged bytes are not charged again. This is an
admission check, not a reservation against other writers or filesystem
overhead. A repair rescans staged bytes before writing; if further
damage would exceed that budget, inspect the stage again. Rerun without
`-n` to repair and finish. A cancelled or completed copy reports its
existing status instead. A damaged published archive still fails.

**How much data is still intact?** The preview counts whole staged
chunks that match the sealed manifest, including good chunks after
a bad one. `intact_bytes + missing_bytes = total_bytes`. Missing
chunks include damaged chunks, unfinished chunks and chunks not yet
received. `damaged_chunks` counts only chunks with mismatched staged
bytes. `first_damaged_chunk` starts at 1, or is `null` when none
mismatch. A matching partial chunk can save writes (`reusable_bytes`)
but remains missing in full. These figures describe the current file,
not a successful repair or publication.

`missing_chunk_ranges` lists the first 32 contiguous gaps as inclusive,
one-based `[first, last]` pairs. For example, `[[1,1],[3,5]]` means
chunk 2 is intact between gaps. A matching but incomplete prefix still
puts its entire chunk in the list. If `omitted_ranges` is nonzero,
more gaps follow; totals and the repair itself include them all.

To see the next page, pass the **last chunk number** in the final
displayed pair, not the number of gaps. For example, after `[63,65]`:

```sh
bay transfer --key "$key" --out "$dest" --resume "$transfer_id" \
  --sha256 "$pin" --repair -n --after-chunk 65 "$archive"
```

`--after-chunk` requires a positive number and `--repair -n`. It limits
only the list and its `omitted_ranges` count. A range crossing the
cursor starts at the following chunk; a cursor past the end returns
an empty list. Each page rechecks the entire transfer. Keep staging
unchanged between calls or start over from the first page. A page
with no entries does not mean all chunks are intact.

**Keep one repair review across pages.** Save `repair_id` from the
first preview. Add `--expect-repair "$repair_id"` to later previews
and to the repair itself. For example, with the same key and archive:

```sh
bay transfer --key "$key" --out "$dest" --resume "$transfer_id" \
  --sha256 "$pin" --repair -n --expect-repair "$repair_id" --after-chunk 65 "$archive"
bay transfer --key "$key" --out "$dest" --resume "$transfer_id" \
  --sha256 "$pin" --repair --expect-repair "$repair_id" "$archive"
```

The ID covers the whole repair map, even gaps outside the current page.
It binds the transfer, source, destination, manifest, staged length,
damaged chunk positions, rate and whether to publish. It describes the
writes, not the exact contents of already-damaged bytes or available
space. Bay rechecks capacity separately. A mismatch at admission refuses
before writing. During repair Bay also checks each staged chunk against
the admitted damage map. If damage has moved, it stops at the first
changed decision, even if the byte total is unchanged. Earlier approved
writes can remain. If interrupted, inspect and preview again: a partially repaired,
published or cancelled copy need not match. This optional check is not
authorization, a reservation, or a replacement for the archive pin.

`--inspect` requires an existing transfer ID and no copy limits. Use it between invocations, not while another process holds the transfer lock. It authenticates the manifest and rechecks completed chunks without appending, repairing or publishing. `paused` excludes any incomplete tail from verified bytes. `staged` means all bytes verified but the destination has not been published; resume without `--inspect` to finish. `complete` means the published file verified, not that ownership moved.

After a disconnect, even an inspection can wait for disk writes from the previous process to finish. Bay syncs staging data or the publication directories before acknowledging progress. A sync failure returns no progress report. Keep the original archive and journal and inspect again after resolving the storage problem.

If the journal or destination changes during publication, the archive can
already exist even though Bay withheld `complete`. Don't delete or overwrite
it. Restore the original private journal location, then inspect the same
transfer ID and verify the destination before trusting it. Likewise,
`staged` requires the destination to remain unoccupied.

For a trusted host UI, launch `bay adapter transfer --resume TRANSFER_ID --key KEY --out DEST ARCHIVE` over private framed stdio. Require `transfer_inspect_v1` and call `Client::inspect_transfer` with the trusted registry owner and transfer UUID. Only the launcher chooses paths; the client cannot supply new paths, resume the copy or run workspace actions on this pipe. The regular `bay adapter` does not offer this capability. A failed observation is not evidence of zero progress or permission to start over.

**Inspect damaged staging from a host client.** Launch
`bay adapter repair-preview --resume TRANSFER_ID --key KEY --out DEST ARCHIVE`
with the original `--sha256` if pinned. Require `transfer_repair_preview_v1`.
Call `Client::preview_repair(owner, transfer, None)` for the first page.
While `omitted_ranges` is positive, pass `Some(&page)` from the previous
call. Every page checks the entire map; a stale continuation requires
a fresh first page. The response gives the missing chunk ranges and byte
counts, not paths, host free space, plaintext or an approved repair. It
uses the unpaced, publish-after-repair preview options. Use the host
CLI to review capacity and choose whether to proceed. This separate
pipe cannot advance, repair, cancel or publish. Published or retired
copies return `stale`; inspect their status on the observation pipe.

A framed transfer reply of `lost` can mean the destination was published
but its directory sync or final verification failed. Keep the journal
and inspect again. Do not start a second transfer or infer a byte count.

**Delegate bounded progress.** Only for a copy started with the same archive pin, the operator can instead launch `bay adapter advance --resume TRANSFER_ID --sha256 SHA --key KEY --out DEST ARCHIVE`. Require `transfer_advance_v1` explicitly at connection time. Inspect first, then pass the trusted owner and that observation to `Client::advance_transfer`. Each request can write at most one additional 1 MiB chunk and the final request publishes the verified copy. A fully staged copy needs just publication. The client can repeat requests to finish the entire copy, but cannot start another, change paths, repair or cancel. Close the pipe to stop delegating; an in-flight step may finish.

**Delegate staging without publication.** Add `--stage-only` to
`bay adapter advance` and require `transfer_stage_v1` **instead of**
`transfer_advance_v1`. Use `Client::stage_transfer` with the inspected
progress. Each request copies at most one chunk. The final reply is
`staged`, never `complete`. Inspect after reconnecting. A staged copy
cannot advance on this pipe, even with a ceiling covering the last chunk.
The host must authorize publication separately. A normal advance pipe
refuses staging requests, so a launcher mismatch cannot silently publish.

**Delegate only the final step.** Start a separate pipe with the original
pin and paths. Do not include chunk, rate or staging flags.

```sh
bay adapter advance --publish-only --resume "$transfer_id" --sha256 "$pin" \
  --key "$key" --out "$dest" "$archive"
```

Require `transfer_publish_v1`, inspect the transfer and pass the `staged`
observation to `Client::publish_transfer`. The host rechecks the full
payload under the journal lock. This pipe cannot fill a missing chunk or
repair a damaged one. If the reply is lost, inspect again: a completed
publication reports `complete`; repeating the old request returns `stale`.
No archive operation changes workspace ownership.

**Delegate a single reviewed step.** An offset alone cannot distinguish
two incomplete writes within the same chunk. To limit a client to the
exact generation reviewed on the host, preview **one chunk** and copy
the resulting `resume_id` to the launcher:

```sh
bay transfer --resume "$transfer_id" --sha256 "$pin" --key "$key" \
  --out "$dest" --stage-only --max-chunks 1 -n "$archive"
bay adapter advance --resume "$transfer_id" --sha256 "$pin" --key "$key" \
  --out "$dest" --stage-only --expect-resume "$resume_id" "$archive"
```

For a step allowed to publish, omit `--stage-only` from both commands.
For publication without copying, use `--publish-only` in both commands
and omit `--max-chunks 1` from the preview. Match any write rate exactly.
Do not combine the pin with `--through-chunk`. A changed generation
returns `stale` even at the same verified offset. Inspection remains
available after the step: inspect after a lost reply, then preview again
and open a new pinned pipe for the next change. The client cannot replace
or remove the launcher's pin.

To limit copying on an advance or staging pipe, set an **absolute** last chunk and a write rate on the host launcher:

```sh
bay adapter advance --resume "$transfer_id" --sha256 "$backup_sha256" \
  --key "$lab/key" --out "$lab/copy.bay" --through-chunk 8 \
  --bytes-per-second 4194304 "$lab/demo.bay"
```

This allows chunks 1–8, not eight more chunks per connection. If six are verified, only two remain authorized. The client can still inspect progress at the ceiling; advancing past it returns `policy_denied`. A ceiling covering the last chunk permits publication, even if the copy was already staged. Choose a lower ceiling to prevent publication through this pipe. The rate paces newly written ciphertext only; a very low rate can hold the journal lock for a long time. Both limits must be positive. They apply only to this launcher, not to other operators. Repeat both flags on reconnect. The observation-only pipe accepts neither flag.

**Reconnect to the same copy.** A transfer UUID is local to its output
directory. Two journals can have the same UUID, owner, source, progress
and limits. Require `transfer_journal_v1` alongside the intended
capability. On the first trusted connection call
`Client::bind_transfer_journal(owner, transfer, None)` and save its opaque
ID. On every reconnect, including a change to staging or publication,
pass `Some(&saved_id)`. A failed match retires the connection. Do not
retry without the saved ID. This option blocks writes until binding
succeeds and checks the journal again under lock on each write.
It authenticates the manifest, not the current payload or progress.
Older connections without the feature have no such check.

The same ID works with the read-only `transfer_inspect_v1` and
`transfer_repair_preview_v1` launchers. When requesting journal binding
on these readers, bind **before the first inspection or repair page**.
A replacement journal invalidates the view even if its verified offset
is unchanged. A repair plan ID still identifies one particular damage
map; it is not the journal ID. Neither reader acquires write authority.

**Check the entire delegation on every connection.** Require
`transfer_authority_v1` alongside the intended write capability
(`transfer_advance_v1`, `transfer_stage_v1` or `transfer_publish_v1`).
Call `Client::transfer_authority(owner, transfer)` before writing. Compare
`transfer_id`, `mode` (`advance`, `stage` or `publish`), `expect_resume`,
`through_chunk` and `bytes_per_second` with the approved launcher.
A `null` pin means no `--expect-resume` restriction. Refuse mismatches,
missing fields and unsupported inspection; do not fall back to the offset
or limits. Two pipes at the same offset may have different approvals.
Publication-only pipes always report null chunk and rate limits. This
reports the configured pin, not whether it is still current: inspect
progress separately and expect stale reviews to fail at write time.

**Check the limits after reconnecting.** Require `transfer_limits_v1`
alongside `transfer_advance_v1` or `transfer_stage_v1`. Call
`Client::transfer_limits(owner, transfer)` before sending a write.
Compare `through_chunk` and `bytes_per_second` with the launch approval.
An explicit `null` means no ceiling or no pacing respectively; missing
fields or an unsupported capability are not permission to proceed.
The reply describes only this pipe. It does not open the journal, inspect
the source or prove that a write will succeed. Inspect progress separately.
Read-only and publication-only pipes do not offer this operation.
This older report cannot distinguish an unpinned launcher from a pinned one.

On a lost reply reconnect with identical arguments and inspect again. Bay compares the expected verified offset under the journal lock. An old offset, cancelled journal or already published copy refuses advancement. A torn chunk resumes only after checking its existing bytes. For large sequential copies prefer `bay transfer --resume`: every independent step rechecks the earlier prefix.

Keep paths and keys stable for the entire copy. Before reporting `paused`, Bay checks the staged prefix again, including previously verified chunks. A conflicting destination, redirected output directory, replaced journal, changed key or damaged prefix can leave bytes on disk **without a progress acknowledgment**. Inspect the original transfer before retrying. Do not discard either source or journal on a failed response.

If `phase` is `paused` **or the final reply was lost**, retry with `--resume` and the same inputs. Keep the private `.bay-transfer-ID` directory beside the archive. Its sealed manifest lets Bay verify the completed destination and return `complete` with zero additional bytes copied. Removing the receipt after completion disables replay but not standalone Verify or Import. Changing the original, substituting another destination or losing the receipt requires independent inspection. A committed destination is never overwritten.

`bay transfer` copies a full archive, not a standalone delta or an owner-bound move. It does not move a writer or copy the key. Use `export --base` and `combine` below for incremental backups. A second file on the same disk is **not** an independent backup.

Stop OMP before export. Its leftover Unix sockets `~/.omp/run/daemon/{daemon,touch}.sock` are runtime endpoints, not recoverable conversations. Bay omits those two sockets, keeps regular files even at the same names and refuses unexpected sockets. Conversation files can contain sensitive text; protect the archive and key separately.

For a stopped Draft or Live workspace with a verified full backup, transfer
only the changes to a destination that already has that base. Keep the
original base and the same private key. A delta is not a standalone
recovery archive.

For **Live**, stop outside writers too. Keep the key, base and output
outside the original folder. Bay reads the enrolled original, not a private
project copy, and refuses a replacement directory at the same path. This
is not a filesystem snapshot. Recovery creates an offline Draft, never
a new writer to that original.

```sh
# Use backup_sha256 from the original full export --verify receipt.
bay export --id demo --key "$lab/key" --base "$lab/demo.bay" \
  --base-sha256 "$backup_sha256" --out "$lab/changes.delta"
# Keep delta_sha256 from the JSON receipt independently of the media.
# On the destination, use that recorded digest, not one read from the copy.
bay combine --key "$lab/key" --base "$lab/demo.bay" --delta "$lab/changes.delta" \
  --sha256 "$delta_pin" --out "$lab/new.bay" --receipt
# Record backup_sha256 from combine as new_pin. After moving the archive:
bay verify --key "$lab/key" --sha256 "$new_pin" "$lab/new.bay"
```

`combine` produces a new encrypted archive, not another writer. Never discard the base until the new archive has passed recovery. A migration still requires its own full rollback backup.

Keep the base and delta at stable paths as separate regular files with
one hard link each. Bay checks the input files again before publishing
and after readback. A byte-for-byte replacement **during** a command
still invalidates that run. If the output was already published, keep
it. Restore the original inputs or independently verified copies and
use the relevant `--compare` command below instead of overwriting the
output. A matching digest alone cannot make a missing base recoverable.

**Check the pair before publishing.** Replace `--receipt` with `-n`.
Bay reconstructs and verifies the entire inventory using an unnamed
encrypted scratch file beside the proposed output. Allow space for a
full archive. It creates no destination and extracts no working tree.
`inputs` identifies the base, delta, delta length and workspace;
`archive_bytes` is the reconstructed size. `pinned` means the delta
matched the supplied `--sha256`. The scratch file is discarded. Only
the subsequent real Combine can give you a pin for the published file.

`combine --receipt` prints the same `verified` inventory and `backup_sha256`
as `verify --receipt` for the **new full archive**. Each reconstruction
uses fresh encryption, so keep the receipt for the copy you actually move.
Bay reads the published ciphertext back to check it against the receipt.
Without `--receipt`, successful reconstruction remains silent and skips
that extra read.

**Lost the Combine receipt?** Keep the archive. If you have the independently
saved delta pin, check that the existing archive contains exactly the
intended result, even if you have several backups of the same Bay:

```sh
bay combine --key "$lab/key" --base "$lab/demo.bay" --delta "$lab/changes.delta" \
  --sha256 "$delta_pin" --compare "$lab/new.bay"
```

This reads the three encrypted files without extracting a tree, writing
a scratch archive or opening a registry. It works even when `BAY_HOME`
is unset or points to a locked vault, provided the three files and key
are independently accessible. It verifies the exact
base and delta, then compares the complete recovered stream including
metadata. A match prints the existing archive's `verify --receipt`
result. Two fresh reconstructions of the same input may both match,
but each has its own ciphertext pin. Do not combine `--compare` with
`--out`, `--receipt` or `-n`. Without the original pair, `bay verify
--receipt --key "$lab/key" "$lab/new.bay"` still authenticates the
archive, but cannot prove which update produced its contents.

`--base-sha256` refuses a different base at export, even a fresh encryption
of the same workspace. Incremental export reports `workspace_id`,
`base_sha256`, `delta_sha256` and `delta_bytes`. These identify the input
and bytes written, not a successful restore. The last verified **full**
export shown in Resources does not advance.

**If receipt output fails:** a verified full export can still be recorded
in Resources. Compare its digest with `bay verify --receipt` on the archive
before using that record. A delta has no registry receipt. If you still
have the stopped workspace, pause outside writers and use the independently
recorded **base** pin:

```sh
bay export --id demo --compare "$lab/changes.delta" --key "$lab/key" \
  --base "$lab/demo.bay" --base-sha256 "$backup_sha256"
```

Bay authenticates the pair and matches the reconstructed stream against
a fresh full export walk, including private home, metadata and history.
No output archive, scratch copy, extraction or registry receipt is needed.
Save `inputs.delta_sha256` independently. Add `--sha256 DELTA_PIN` to
check a known delta pin too (`delta_pinned: true`). A match proves the
contents agree, not when the backup was made or which equivalent copy
was first. If the source has changed, keep the existing pair and export
to a **new** path. Without the source, `bay combine -n` can identify and
verify the pair in hand but cannot establish which version you intended.

`--sha256` identifies the exact encrypted **delta**, not the base or the
newly encrypted result. Without it, another valid delta for the same base
could restore an older state. The delta always requires its own exact base.
A mismatched pin publishes nothing. A correct pin identifies a version;
it does not tell you whether a newer version exists.

To continue work from a workspace backup, choose a fresh name. Preview and confirmation decrypt into private scratch space inside the registry. With a mounted encrypted registry this keeps staging on the encrypted volume. An interrupted fork can leave private scratch files there; do not mistake them for a published workspace. Keep enough free space for the restored tree and history.

**From an empty or populated library:** press **I** in `bay -i` or search
`:import backup`. Use a private terminal: the file paths are visible.
Choose a new name, give the absolute archive path, the lowercase SHA-256
saved separately at export and the absolute **path** to the key file.
Never type the key itself. The highlighted Bay is not the destination.
Review the source UUID, retained point count, barrier, save policy and
budget. Space advances; **Y** on the last page confirms. Esc cancels.
Bay verifies the approved kit again and selects the newly registered
offline Draft without launching a shell. Inspect its recovered startup
files before opening. For a selected group member, deferred image checks
or a different budget, use `bay fork` on the host.

**One publication per review.** From `7464a8d7b4`, a single-workspace fork (including a selected group member) retires the review for that destination name immediately before publication. A competing publication invalidates a preview in progress, even if the other workspace is already renamed. Renaming the recovered Bay does not make the old confirmation usable. Other names have separate reviews. Preserve the complete registry, including its private review markers; deleting those records or restoring an earlier registry loses this protection.

**Published UUID but command failed?** Do not create a replacement.
Enrollment, Fork, kit restore, conversation fork, upgrade and Trial
promotion can publish a new workspace before a sync, registration or
output error. Save the reported UUID. Check `bay status --id UUID` and
`bay registry backfill -n` in the same registry. A visible directory
after a failed sync is not proof it will survive a power loss. Verify
storage and keep the source backup before approving any repair.

**Lost reply?** Check `bay list --json` and `bay registry backfill -n` before doing anything else. A listed new UUID may already be committed even if registration was interrupted. Verify its ancestry and local history as below. Review **every** missing registration against your inventory before `bay registry backfill --confirm PLAN_ID`; this operation records all listed missing markers together. If the registry is intact and no workspace was published, obtain a new fork preview. Never infer success from a private staging directory or review marker, and do not retry a confirmation blindly.

```sh
bay fork recovered --key "$lab/key" "$lab/demo.bay" -n
bay fork recovered --key "$lab/key" "$lab/demo.bay" --confirm "$plan_id"
bay ancestry --id recovered
bay ancestry --id recovered --verify
bay checkpoint verify --all --id recovered
bay ancestry compare "$lab/demo.bay" --key "$lab/key" --sha256 "$backup_sha256" --id recovered

# Inspect the inherited snapshot before extracting anything.
bay ancestry browse POINT --id recovered
bay ancestry browse POINT --text hello --id recovered
bay ancestry browse POINT --host --text hello --id recovered
bay ancestry diff POINT --paired --id recovered
# Use an existing private parent. Do not create the final directory.
bay ancestry extract POINT --out "$lab/paired" --paired --id recovered
bay ancestry diff EARLIER LATER --id recovered
mkdir -m 700 "$lab/earlier"
bay ancestry --id recovered origin --out "$lab/earlier"
# For a paired point, use a separate empty private directory for the host half.
mkdir -m 700 "$lab/earlier-host"
bay ancestry --id recovered POINT --out "$lab/earlier-host" --host
# Recover the files that existed just before a restore on the source.
bay ancestry --id recovered --receipts
bay ancestry usage --id recovered
bay ancestry extract RECEIPT_ID --out "$lab/before-restore" --receipt --id recovered
```

`ancestry extract` publishes a new directory after verification, just
like `checkpoint extract`, but reads the fork's inherited history.
The default is the saved workspace. Use `--host` for the saved original,
`--paired` for both `workspace/` and `host/` together, or `--receipt`
for a Restore preimage. A missing side or damaged object prevents
publication. The older `ancestry POINT --out` form above populates an
existing empty private directory instead. Neither command applies edits
or replaces a working tree.

**Was a source checkpoint still saved at export?** Stop the fork and run
`bay ancestry lookup HISTORY_UUID POINT --id recovered`. Use the source
`history_id` from `bay ancestry` and the original checkpoint ID. The
inherited index reports `retention` and `recorded_session` as they
stood at backup, even for expired points. It cannot recover deleted
files or verify their contents. Use `bay ancestry --verify` to check
retained data. The fork has a separate `origin` and history UUID;
`bay checkpoint lookup` reads only that new history.

**Did the recovered files match the backup?** Before opening the
recovered Draft, run `ancestry compare` with the digest saved separately
at export. It checks the current project and private home, archived
settings and inherited timeline against the encrypted backup without
writing another copy. A later edit or changed modification time can
break the match without damaging the backup. `ancestry --verify` alone
checks the inherited points, not the working files.

Keep the archive and recovery key in place throughout comparison. Before
reporting a match, `ancestry compare`, `export --compare`, `group compare`
and `group receipt --compare` recheck the key bytes and the single-link
archive’s identity and metadata. If a file moved or changed, verify the
intended copy and repeat the read-only comparison. A match does not
reserve either input against future changes.

For a Draft recovered from a group, use the **full group archive and
its digest**. Bay uses the original member ID in the fork receipt.
It verifies the rest of the archive but does not inspect any sibling's
current files or list sibling IDs. Use `group receipt --compare` to
check all recovered members together. Neither check covers current
grants, startup, new history or ownership transfer.

**Which Beginning am I looking at?** `ancestry browse origin` opens
the original Bay's saved Beginning. `checkpoint browse origin` opens
the fork's own Beginning. Use `--host` for the saved host component.
Text previews escape terminal controls and reject binary, linked and
oversized files. `ancestry diff` compares only inherited snapshots:
`--paired` compares Host to Draft, `--parent` uses the immediate saved
parent, and two IDs with `--host` compare host components. Neither
command uses the current checkout, extracts files or imports conversations.

**Two histories use disk space.** `bay checkpoint usage` measures local
saves. On a stopped fork, `bay ancestry usage` measures the inherited
history separately. `apparent_bytes` sums file and directory lengths;
`allocated_bytes` counts blocks, not unique physical extents. Neither is
a promise about free space. `protected_and_pinned_bytes`, `undo_only_bytes`
and `max_storage` in the inherited report refer to the original timeline.
They do not consume the fork's rolling budget. Resetting local history
does not reclaim those bytes. Busy or unfinished inherited history fails
inspection rather than returning zero or performing cleanup.

**Keep the original backup and key.** Exporting a fork saves its own
timeline, not the inherited one. Even an inherited pinned checkpoint is
excluded. Check `excluded_ancestry` in `bay export -n` (full or delta)
and each `bay group backup -n` member. `null` means no fork markers;
`unavailable` means Bay could not inventory the exclusion. The source
UUID and `recorded_archive_sha256` identify earlier media from the
local receipt, not a fresh check of those media. Compare against your
independent pin and verify that archive separately before retiring it.

**Keep private edits separately.** In full and incremental `bay export -n`
reports, `excluded_profile_recovery` shows the number and logical bytes
of plaintext edits preserved by `bay profile repair`. A group backup
preview reports the same exclusion per affected member. Null or absent
means no copies were found by this check; `unavailable` means the count
is unknown. This is metadata only, not a check of their contents.
Run `bay profile status --recovery --list --id UUID` privately and
preserve needed edits securely before retiring the source. Neither
those copies nor their lookup records travel with the archive.

### Pack a full backup and its direct ancestors

On the stopped source, compare the full archive against the current
workspace or exact group. `--backup-set` returns a **private JSON packing
list instead of the usual comparison report**. Use a new file outside
all workspaces. Keep its SHA-256 independently of the media, along with
the reviewed archive pin. Do not use a digest supplied by the untrusted
copy itself.

```sh
umask 077
bay export --id api --compare "$disk/latest.bay" --key "$key" \
  --sha256 "$archive_pin" --backup-set > "$disk/set.json" &&
  sha256sum "$disk/set.json"
# Group alternative, using absolute paths:
bay group compare "$group_id" --revision "$revision" --key "$key" \
  --sha256 "$group_pin" "$disk/group.bay" --backup-set > "$disk/group.json" &&
  sha256sum "$disk/group.json"
```

The list identifies the current archive, each workspace UUID and, for
groups, the group UUID and revision. An `excluded` row records the
previous source UUID and original archive digest from the fork receipt.
A lost inherited directory does not erase the receipt. `unavailable`
means unreadable evidence; `unrecorded` means no markers, which cannot
distinguish an original workspace from missing legacy records. Neither
means “no ancestry”. No paths, names, keys, session contents or authority
are included. Deltas need separate base and delta verification; use a
full export for this list.

On another host, before installing Bay data or loading any key:

```sh
bay verify --set "$disk/set.json" --sha256 "$list_pin" \
  --archive-sha256 "$archive_pin" "$disk/latest.bay" \
  --ancestor "$disk/previous.bay"
```

Provide each distinct recorded ancestor once, even if several members
share a group archive. Omit `--ancestor` for a list with no known media.
`missing` maps absent digests to affected member/source pairs. Unlisted,
duplicate, changed or missing media fail the check. **`all_listed_media_match`
only covers the listed ciphertext.** `lineage` remains `unknown`, even
on success. Carry earlier packing lists, independent pins and separately
held recovery keys for every generation. Repeat the check for each list,
authenticate every archive with `bay verify --receipt --key KEY --sha256
PIN ARCHIVE`, compare the source identities, and rehearse an offline
restore. The list neither proves the local fork receipt was accurate nor
covers separately stored tools, sealed files or identities.

**Why is ancestry unknown when every listed file matches?** In the
keyless report, `unavailable_fork_receipts` is the subset of
`unknown_ancestry` where Bay could not read or validate the fork
evidence. The remaining unknown UUIDs had no record. Check older
lists and backups for both. `unavailable_local_inventories` is separate:
the fork receipt identified a parent archive, but Bay could not inspect
the local inherited history when it wrote the list. You still need that
parent archive. Providing it clears a missing-media warning, not the
historical inventory warning. Neither check reads the current registry.

**Does this list describe the archive I have?** With the recovery key,
check one full archive against the independently pinned list, even if
the original registry and earlier media are gone:

```sh
bay verify --set "$disk/set.json" --sha256 "$list_pin" \
  --archive-sha256 "$archive_pin" "$disk/latest.bay" \
  --membership-only --key "$key"
```

`current_membership_only` authenticates the full archive and compares
the exact workspace UUIDs, plus group UUID and revision when applicable.
The receipt shows the count, group identity and both pins, not workspace
IDs or ancestry claims. It does not verify parent links, check present-day
files or transfer ownership. Do not combine it with ancestor or parent flags.

**Authenticate one direct link group.** If you kept both lists, compare
each against its own authenticated full archive. Use the earlier list's
independent pin and the original archive's independent pin, not values
copied out of the child list. Do not pass `--ancestor` in this mode.

```sh
bay verify --set "$disk/set.json" --sha256 "$list_pin" \
  --archive-sha256 "$archive_pin" "$disk/latest.bay" --key "$key" \
  --parent-set "$disk/previous.json" --parent-set-sha256 "$previous_list_pin" \
  --parent-archive "$disk/previous.bay" --parent-sha256 "$previous_pin" \
  --parent-key "$previous_key"
```

Each archive must match its list's exact workspace membership and, for
a group, UUID and revision. `verified_direct_links` identifies every child
claiming that parent digest and its source in the authenticated parent.
One parent group can cover several children and have additional members.
`other_members` are **not** checked for parent links in this invocation.
Repeat for other media. This checks the consistency of trusted receipts
with archived identities, not derivation of files, completeness of lineage,
ownership transfer or restorability of every workspace.

A busy inherited history or unfinished capture or restore blocks listing,
verification and extraction in the CLI and inspection in the console.
Bay does not finish local recovery on your behalf when you inspect a fork.
Wait for the writer to finish. If the interruption persists, keep the
damaged copy and recover separately.

A fork has its own UUID, Beginning and offline shell. Even a Live backup opens as a private Draft. It restores project and private home, not permission to use a host directory, account, channel or startup command. Review private files for embedded secrets and executable startup hooks. By default, reinstall the exact pinned image first. For file recovery without it, add `--defer-images` to both preview and confirmation. `image_verification_deferred: true` means the image pin was retained but local availability was not checked. You can verify history before reinstalling. Execution still needs the approved image; Bay never substitutes host tools. Source checkpoints are separately browsable, not part of the fork's rolling retention. Keep the original archive: exporting a fork does not recursively archive its ancestors.

**Verify both histories after recovery.** In `bay -i`, press **h** on the stopped fork, then **A** for a read-only list of inherited points. Press **Esc** to return to the fork's own History. **V** verifies the complete inherited history; lowercase **v** verifies only the selected local checkpoint. No inherited point can be applied, unpinned or restored over the fork from this view. On the stopped fork, `bay ancestry --id recovered --verify` reads the source checkpoints, including host components, sealed session bytes and Restore Undo data. It returns the source UUID and verified point count only after all checks pass. Plain `ancestry` lists metadata and can still succeed with a missing data file. `checkpoint verify --all` checks the fork’s own history instead. Neither check decrypts conversations or compares the current project. If inherited data fails, keep the fork and its latest edits intact and recover a separate copy from the original backup.

Fork writes the source’s effective checkpoint triggers and lifecycle settings as explicit workspace overrides. This preserves a preset even when the destination has different defaults. To follow a different preset later, remove the corresponding trigger overrides and review `bay config refresh -n`. The preview shows `source_max_storage` and `max_storage` in bytes (`null` means unlimited). The source checkpoint budget applies to the fork’s **new** history, not its separately retained ancestry. If the current project has outgrown that budget, confirmation refuses publication. Review again with `--budget 2GiB` or `--budget unlimited` and use the same option at confirmation. This does not change the archive. A changed destination store also requires fresh review.

For a Go v1 **VM backup**, use `bay import --vm --key KEY --out NEW_DIR ARCHIVE`. The private directory contains `manifest.json` and `object-000`, `object-001`, … in manifest order (I: image, S: snapshot, P: profile). Treat these as sensitive plaintext. Bay checks the authenticated end and every object before publishing the directory. It refuses owner-bound moves. Extraction neither boots nor registers the VM.

## Clone without a host checkout

In a disposable registry, start with an empty **Process Draft** and a trusted Git smart-HTTP service. This example assumes a test service on the host at `127.0.0.1:8080` serving `/team/project.git`. It does not use host Git credentials. Run these commands on the host:

```sh
bay enroll project --empty --barrier process --network balanced --entry shell
bay policy grant-git readgit --id project --operation fetch --ttl 5m \
  --url http://127.0.0.1:8080/team/project.git
# Obtain the full default-branch commit ID from an independent trusted source.
read -r commit
bay clone --id project --route readgit --commit "$commit" -n
# Check the workspace, upstream, grant expiry and commit before approving.
read -r clone_review
bay clone --id project --route readgit --commit "$commit" --confirm "$clone_review"
bay policy revoke readgit --id project
bay status project --git
point=$(bay checkpoint --id project --label cloned)
bay checkpoint pin "$point" --id project -n
# Review the point, then enter the displayed plan_id:
read -r pin_review
bay checkpoint pin "$point" --id project --confirm "$pin_review"
bay open project
```

`bay clone` needs a stopped Process Draft enrolled with `--empty` and
a current fetch grant on Balanced or Restricted. On Restricted, omit
credentials, preview the grant with `-n` and approve it with `--confirm`
before reviewing the separate clone. If `network.required`
is set, only the selected fetch (for example `readgit:git.fetch`) can
be required. Bay refuses other dependencies rather than exposing extra
routes to Git. Revoking a required fetch will block the next normal
launch until it is approved again or the requirement is removed.
Preview does not contact the server. Confirmation
uses just that route and a disposable home, not your Bay's own Git settings
or tools. Bay checks the default branch tip against the full lowercase
commit ID before checkout. Only that branch is cloned, without tags or
submodules. Inspect the content before opening: a matching commit is not
a trust decision about project code.

The project must still be empty when Bay installs the staged checkout.
A moved branch, expired route or competing file prevents installation.
For both remote clones and local WIP recovery, Bay compares the actual
file and directory names with the pinned Git tree before installation.
If the filesystem combines two spellings, or Git omits a tree entry,
the checkout is refused. Use case-sensitive storage for projects with
case-distinct names. This is a path check, not a content comparison
after Git's checkout conversions.

<a id="folding-clone-lab"></a>
<details>
<summary>Test a case-folding checkout without changing the host filesystem</summary>

On a trusted Arch-style Linux x86-64 test machine with KVM, the
[clone lab](../../scripts/rust-clone-fold.py) runs the normal Process
controller inside a disposable computer. This is **not** a new barrier
or a requirement for ordinary clones. Use a reviewed
[Q35 boot directory](#full-vm--q35-on-linux), a kernel with built-in
Unicode, tmpfs case folding, user namespaces and cgroup v2, the system
Python, Git and the usual Process tools. The lab uses the distribution's
`/usr` layout and `ldd` on installed system tools. Supply a trusted Bay
executable and its independently recorded SHA-256.

```sh
systemd-run --user --scope -q -p Delegate=yes -p MemoryMax=10G \
  -p MemorySwapMax=0 -p TasksMax=2048 \
  /usr/bin/python3 -IBu scripts/rust-clone-fold.py \
    --bay "$bay" --sha256 "$host_pin" --boot "$boot" --kernel "$kernel"
```

The guest has no attached disk, network card or shared host folder.
Its Git server uses loopback. Only the fresh staging directory inside
the guest gets `+F`. Require both Balanced and Restricted collision
refusals and both ordinary checkout and recovery results. A setup
failure is not a refusal by Bay. This does not test the storage backing
your own workspace.

</details>

An **installed but output failed** message means the checkout already
landed; do not repeat confirmation. **Durability uncertain** means it
landed but a directory sync failed. Keep the source and check storage
before relying on that copy. A successful offline HEAD check cannot
prove the directory will survive power loss.

After a lost reply, check `bay clone --id project --verify --commit "$commit"`
before retrying. This compares the stopped Draft's local HEAD offline, even
after withdrawal. A match can still report dirty files. It does not verify
the remote, prove which operation installed the commit, or compare every
file. An empty project, mismatch or unavailable Git observation fails the
check. Inspect `bay status project --git` before taking further action.
During a fetch, use `bay emergency-stop project` from the host to cancel
without a checkpoint. After an abrupt controller exit, use the same command
to reconcile the abandoned scope. `retired abandoned scope without
checkpoint` means Bay verified that no workload remained and cleared
the stale record. It does not mean the checkout was installed. Check
the project before retrying.
`bay trial cleanup --staged` lists inactive private staging attempts.
Preview `bay trial cleanup --staged ATTEMPT -n`, check the destination UUID,
then replace `-n` with `--confirm PLAN` to remove that temporary copy only.
This also removes the abandoned clone's private listener socket. It never
removes the installed project or another attempt's listener.
Revoke the fetch grant even on failure. Ordinary runs retain
access until withdrawal or expiry. Git's `origin` uses the local broker
address, not an upstream credential.

**Rebuild in another registry.** Save the preview's `review.recipe_toml`
as a private host file (0600). It contains only `version = 1`, the
canonical upstream `url` and the full `commit`. Treat the URL as private.
This is a separate file from a tool recipe. It contains no credentials,
permissions, conversations, local edits or Git objects. For example, to
extract it from a saved preview on a trusted host:

```sh
(umask 077; set -C; jq -er '.review.recipe_toml' < clone-review.json > seed.toml)
```

Enroll another empty Process Draft and separately approve a fetch route
to the exact same repository. The local route name may differ. Review
the new workspace and authorization; the original approval cannot move.

```sh
bay clone --id second --route freshgit --recipe seed.toml -n
read -r new_review
bay clone --id second --route freshgit --recipe seed.toml --confirm "$new_review"
bay policy revoke freshgit --id second
```

If the upstream default branch has moved, Bay will not silently substitute
its new tip. Use a verified backup to recover the older state or review a
new commit. A seed file is not an offline backup.

**Beginning is empty** in this flow. Installing the clone does not open
the Bay or create a checkpoint. Save and pin the clone before working;
an ordinary rolling save can expire.

After Stop, use `bay restore "$point" --id project -n` to review returning to the clone. Restoring local Git state neither rewinds a remote branch nor revives a revoked grant. To publish deliberately, separately grant `--operation push` under another route name and use its broker URL explicitly. A push grant is not branch-scoped. Local ahead/behind counts cannot prove remote publication. Keep a verified independent backup for private files and conversations.

### Recover work in progress as Git

Press **W** in `bay -i`, search `:git wip`, or type `wip` in plain mode. Bay verifies the latest local bundle on demand and shows its save number, upload evidence and recurring policy without displaying host paths, account names, URLs or ref names. This can take time for a large bundle. Lowercase **w** is still Watch. An older acknowledged save does not cover a newer one. This view does not compare current edits, check a timer or contact a remote.

For an authorized or paused schedule, **Account deadline at approval**
shows the saved expiry in UTC, not the current state of the account.
**Not recorded** means the schedule has no saved deadline. Never infer
that an account is still valid. The shared Git WIP observer omits the date.

A Git bundle is for recovering the working tree **and its reachable Git history** on another machine. It is not a workspace checkpoint or a copy of the private home. In a Process Bay with a committed repository at the root, pause writers, then use:

```sh
bay wip save --id project
bay wip status --id project
bay wip save --id project --if-changed
bay wip list --id project
bay wip find --id project
bay wip inspect 1 --id project
```

**Compare from the console.** In a Process Bay, pause writers and press
**W → c**. Bay checks the exact save shown. If another save replaces it
while the page is open, press **Esc** to refresh rather than comparing
against an unseen replacement. In `--plain`, type `wip compare` to
sample the latest save at command time. Both views compare HEAD and the
working tree separately, without showing paths, commit IDs or contents.
Neither saves, uploads nor contacts the remote.

If **W** cannot offer comparison, press **f** to check for a local
bundle. In `--plain`, type `wip find`. The search runs on demand against
the current shelf. It shows a save number, not a path or commit ID.
If the first four fail, follow the displayed command to look further.
It never replaces a damaged save or selects an older one for upload.

**Does this save still match?** Pause writers and run `bay wip compare`
for the latest save, or `bay wip compare 1` for an earlier one. This
verifies the local bundle and samples the Process checkout without
creating a save or contacting a remote. A successful comparison can
report differences. Read both `parent_matches` (same HEAD) and
`tree_matches` (same Git working tree under the capture rules below).
A commit can change HEAD without changing the files. Neither flag
compares private home, ignored extras, staging boundaries or remote
state. An unsuccessful sample fails rather than reporting a mismatch.
This does not run `git fsck` on the checkout or verify all older objects.

`save` captures current working files, deletions, executable bits, symlink targets and nonignored untracked files into a synthetic child of HEAD. The current index determines **membership** (including force-added files), not bytes. It leaves the branch, real index, checkpoint list and remote alone. An ignored file may still be tracked or present in earlier commits. Do not share a bundle on the assumption that `.gitignore` removes history.

The offline observer has read-only project access and a private scratch index. It reimports the bundle without the source objects and runs strict Git verification. Capture compares the parent and tree again and rejects a changed run. This is a sampled view, not a freeze of external editors. Stop first for otherwise busy projects. The command also works stopped without starting a run. Unsupported repositories (including shallow clones, linked worktrees, configured filters, hidden index entries and submodules) or bundles over 512 MiB can fail; keep normal checkpoints for complete recovery.

On case-sensitive Linux storage, a checkout with `core.ignoreCase=true`
can contain both `tracked` and `TRACKED`. Save and Compare match tracked
files by exact spelling while still honoring case-folded ignore rules for
new files. Recover onto case-sensitive storage to keep both names distinct.

The JSON result identifies the latest local sequence, commit and digest. `status` checks the local receipt and bundle; it does not contact a remote. `--if-changed` skips rebuilding for the same parent and working tree. Use it for a tick from a trusted host timer. Nothing is scheduled by default. Older bundles stay under `$BAY_HOME/wip/UUID/` independently of rolling checkpoints. They are **not encrypted by this command**. Keep a separate protected copy and its expected SHA-256. To recover, verify the digest, clone the reported absolute bundle path into a fresh folder and compare HEAD with `latest.git_commit`:

```sh
sha256sum -- "$bundle"
git clone --no-local --template= -- "$bundle" recovered
git -C recovered rev-parse HEAD
git -C recovered fsck --strict
```

**Lost the save number?** `bay wip list` reports the latest receipt
(`recorded`, `absent` or `unavailable`) separately from up to 20 older
candidate numbers. A recorded receipt does **not** verify the bundle.
The archive lists filenames, not validated receipts. `skipped_entries`
flags unexpected names or file types. If `next_before` is not null, use
`bay wip list --before NUMBER` with that value for the next page. During
an interrupted save, the current number can also appear in the archive.
No remote, publication record or project file is read.

**Which save still checks out locally?** `bay wip find` checks up to four
distinct numbers, newest first, including the latest pointer. Unlike
`list`, this can read up to four 512 MiB bundles. It stops at the first
valid receipt, bundle digest and advertised commit. Use `sequence` and
`git_commit` from `outcome: found` to review a recovery. `unavailable`
lists higher numbers that failed checks. `more` means try `bay wip find
--before NUMBER` with `next_before`. `none_verified` means no match in
the remaining range, not permission to delete anything. Check
`latest_unreadable` and `skipped_entries` for incomplete evidence.
Each page is independent. No checkout, repair, network or upload occurs.

**Need an earlier save?** `bay wip inspect 1` verifies save #1 against
its own receipt and returns `bundle` and `save`, not a publication
verdict. Use `save.git_commit` for the comparison above. No remote is
contacted and the current save stays selected. Before advancing, Bay keeps
the previous receipt under `$BAY_HOME/wip/UUID/history/`. An archived save
can still be checked if the latest bundle or receipt is lost. This cannot
reconstruct receipts discarded by older versions. Preserve the whole shelf:
a matching copy of the current receipt can also mean an interrupted save,
not proof that a newer save never existed. If the current and archived
receipts claim the same number for different saves in this Bay, `inspect`,
`compare NUMBER` and `clone --wip` refuse that number. Keep both copies
and restore a consistent shelf; you can still check other numbers.
These local checksums do not protect against rollback by the operator.

The [disposable recovery drill](../../scripts/rust-wip.py) checks Git SHA-1 and SHA-256 repositories, Draft and Live, ignored and staged changes, and damaged receipts and bundles. With `--cuts` and a debug build it also changes supervisor epochs during capture and limits the test process's observed space without filling a host disk.

Use `python3 -IB scripts/rust-wip.py --bay "$bay"` in a
[dedicated guarded scope](#guarded-development-rehearsals). Bay checks
resources before the first Git command and again before the Live case.
For the separate publication drill, use the **wrapper**
`python3 -IB scripts/rust_rehearsal.py wip-publish --bay "$bay"` in its
own scope. The original publication script has no admission check.

**Recover without running Git on the host.** Stop the source Bay. Use
its full UUID and the `save.git_commit` returned by `wip inspect`. In
the same registry, enroll a separate empty Process Draft:

```sh
bay wip inspect 1 --id "$source_uuid"
bay enroll recovered --empty --network off --yes
bay clone --id recovered --wip "$source_uuid" --save 1 --commit "$oid" -n
bay clone --id recovered --wip "$source_uuid" --save 1 --commit "$oid" --confirm "$plan"
bay clone --id recovered --verify --commit "$oid"
```

Review the destination, save number, bundle digest, tree and parent before
confirming. Even if the latest save is damaged, an intact older receipt and
bundle work. Bay verifies the staged copy, imports Git objects offline in
isolation and checks out the synthetic commit on `main`. This transfers
reachable history, including deleted content in earlier commits. There is
no remote, route, private home transfer or launch. Neither Bay may be
running, awaiting a transfer or mid-checkpoint. The destination must
not require routes. Objects outside the selected commit's history
prevent installation, even in a bundle with a matching checksum.
A nonempty project blocks installation. After a lost reply check local
HEAD before retrying. Beginning stays empty: checkpoint the result before
working. The source shelf, edits and checkpoints do not change.

### Send one saved tree to a private Git repository

For a **Balanced Process** Bay, use a private host account with `operation = "git.push"`, the exact HTTPS `.git` repository URL and a `max_ttl_seconds` of at least 120. The credential reference supplies the complete Authorization value. Verify repository access controls and CI triggers first: **a ref name is not a privacy boundary**. No run-wide push grant is needed. Off does not queue work for later.

```sh
bay wip publish --id project --account backup --label friday -n
bay wip publish --id project --account backup --label friday --confirm "$plan_id"
bay wip status --id project
```

Check the reviewed account, URL, sequence, commit, digest and `refs/heads/bay-wip/UUID/friday`. Labels take 1–48 ASCII letters, digits, hyphens or underscores. Preview makes no requests. Confirmation sends the reviewed bundle’s **entire reachable history**, not newer edits, using Git smart HTTP. Changing the local save, account, credential reference or workspace revision requires review again. A two-minute host operation can only request creation of this one ref. It cannot advance even a fast-forwardable branch. The receiving server must support Git status reporting and the same object format; redirects are refused.

`confirmed` means the server acknowledged unpacking and that exact ref. It does not recheck what exists today. `attempted-unconfirmed` includes disconnects **after** creation. Inspect the remote before deciding to send again. Each attempt reserves its label locally, even after failures; preserve the `ref-*.json` records with the shelf. A new save starts at `not-attempted`; `last_attempt` and `last_confirmed` identify their own saves. No automated retry, remote cleanup or remote deletion on Restore.

**If a shelf is incomplete:** `missing-baseline` means Bay found a policy or publication evidence without `latest.json`. Restore the verified shelf instead of starting over at sequence one. A valid send receipt newer than the baseline, or for different bytes at the same sequence, also blocks advancing that baseline. A broken upload log alone does not prevent saving locally. If an attempt record is missing or inconsistent, `publication: unavailable` means **unknown**, not safe to resend. Verify the remote independently and restore consistent records before another upload. Never discard per-ref files to free labels.

Each new attempt records a checksum of the set of reserved filenames, including older attempts. Bay also cross-checks the latest attempted and acknowledged records. Older shelves gain this inventory on their next attempt; Bay cannot detect earlier losses retroactively or detect a rollback of all evidence together. Re-preview older one-shot approvals after upgrading.

### Authorize recurring uploads separately

A pending transfer, settings update or migration blocks new broker
grants and Git publication. A running broker that detects the hold
cuts off the route; it cannot recall bytes already delivered. Check
the remote before retrying an unconfirmed upload. Completed Git saves
remain inspectable, and you can still withdraw access or disable a timer.

Use `save --if-changed` alone for local recovery. For recurring disclosure, save a baseline first, then review a **different** policy. No timer is installed. Neither a one-shot confirmation nor an existing push grant can authorize recurring uploads.

```sh
bay wip schedule --id project --account backup --prefix daily- --interval-seconds 300 -n
bay wip schedule --id project --account backup --prefix daily- --interval-seconds 300 --confirm "$plan_id"
bay wip tick --id project --policy "$policy_uuid"
bay wip unschedule --id project --policy "$policy_uuid"
```

Schedule **only the third command** on the trusted host. Use the workspace UUID instead of `project` and the returned policy UUID. The minimum interval between uploads is configurable from 60 to 86400 seconds. Consent includes **future** Git content and reachable history until disabled or superseded. Each changed tick saves locally first. A successful upload creates a fresh ref under the reviewed prefix with a padded sequence and random suffix. An unchanged tick doesn't need the credential. Early ticks save locally without queuing a push. Neither manual saves nor a later authorization upload an unchanged baseline.

A changed destination, credential rotation or missing acknowledgement can leave the schedule `paused`. Check `bay wip status` and inspect the remote before reviewing a replacement. A replacement gives you a new policy UUID, so update the host timer. Remove that timer and run `unschedule` to disable future ticks. This doesn't cancel an upload already sent, delete local or remote data, or change checkpoint defaults.

**What if the terminal stops reading?** A slow receipt does not hold
the Git shelf or registry lock. If output fails after a save, upload,
authorization or cancellation, read the diagnostic and check `bay wip
status --id UUID` in a private terminal. The receipt describes that
operation, not a guarantee that another operator has not acted since.
Do not repeat an upload or install a timer based on a missing reply.

**What travels?** `git_wip` in `bay manifest`, migration state, mode
previews and group backup members reports the local shelf and schedule
state only. A present directory is not proof of an intact bundle. A null
schedule means no recorded policy. `unknown` means Bay could not check;
it blocks switching but does not prevent a separate project backup.
Git shelves, receipts and timer policies stay on this host. The project
can still contain a complete `.git` directory in the encrypted backup.

Confirmation reads the credential once to pin its contents in the private policy. Keep that policy private. The cooldown starts at acknowledgement, using host time. If `status` shows `missing-baseline`, restore the complete verified shelf before resuming. An absent `latest.json` is **not** consent to re-upload an old tree.

## OMP and network access

**Choose the smallest useful network policy.** `off` has no broker, including for inference. `restricted` permits individual reviewed endpoints without a broker credential. `balanced` adds separately granted account use and Git publication. None of these grants general Internet access. The default is unchanged. Restricted is for Process Drafts, not Live or guests.

```sh
bay enroll limited --empty --network restricted -n
bay enroll limited --empty --network restricted --confirm "$enrollment_review"
bay policy grant-model chat --id limited --model demo --url "$chat_url" --ttl 10m -n
bay policy grant-model chat --id limited --model demo --url "$chat_url" --ttl 10m --confirm "$plan_id"
bay policy list --id limited
```

Review the exact destination, operation, data disclosed and duration **on the host**. Start a new run after granting. All processes inside can use the named route at `http://127.0.0.1:48891/chat/v1/chat/completions`. The upstream can receive code and prompts even without a login. A Git fetch route can send negotiation and request data; a pinned package request reveals its timing. These are service permissions, not content filters. Restricted requires `-n` and `--confirm` for each grant. It refuses broker credentials and accounts, Git push, WIP uploads and model delegation to Trials. It cannot make a token you put in the project private. Use `bay policy revoke --all --id limited` to withdraw routes. No redirect grants access to another destination.

**Block launch without a required route.** In the host-owned workspace preferences or defaults, or under `[settings.network]` in a reusable profile:

```toml
[network]
mode = "restricted"
required = ["chat:model.chat", "read:git.fetch"]
```

The list names dependencies, **not permissions**. Approve each endpoint separately. Each name must match the operation (`model.chat`, `git.fetch`, `package.download` or, on Balanced, `git.push`). Use up to 32 different names. An explicit `required = []` replaces an inherited list. Off cannot require a route. Settings kits inventory these dependencies; restored copies start offline without them.

`bay group check` reports `required_route_unavailable` when a stopped member lacks eligible saved routes. The group client only sees the reason, not the route or credential. Explicit offline enrollment and offline migrations pin an empty list even if your defaults require a service.

**What will a new configuration require?** `bay config refresh -n` and
single-profile Absorb previews label every service operation as **New
requirement**, **Still required** or **No longer required**. Switching
`repo:git.fetch` to `repo:git.push` removes one requirement and adds
another. For scripts, `bay config explain --sources` returns the same
three lists in `network_effects`. They describe launch requirements,
not provider connectivity or permission to use a service.

**Before removing a network override**, use `bay config explain network.mode`
or `bay config explain network.required` in a private terminal. Each
`network_effects` view compares required names and operations with the
approved settings. Removing just `required = []` can bring back a dependency.
Restoring a Restricted default while keeping a required Git push is
incompatible. An error under `without_override` means fix that combination
first. `grants_checked: false` means the comparison checks configuration
only. Dropping a requirement does not revoke a grant; adding one does not
authorize it.

**Will a settings refresh keep my service grants?** No. Confirming
`bay config refresh` writes a new generation, even for a retention-only
edit. A follower profile update also changes each adopted generation.
The old grants can remain listed as withheld. A preview changes nothing.
After adoption, check `bay policy required` and `bay policy list`, withdraw
stale grants and explicitly approve only the routes still needed. A
required route blocks launch until the new generation has its own approval.

**Will my agent have a model route?** For a stopped Process Bay configured
to open OMP or Pi, check `bay status`, Next open (**p**) or `agent_readiness`
in `bay plan`. `offline` means networking is off. `no_route` means there
is no saved model route. `unavailable` means none are eligible; inspect
expiry and withholding in Service routes (**r**). `unverified` means Bay
couldn't check the policy. `tool_unavailable` means check staging first.
`eligible` means at least one model route passed saved metadata checks,
not that your chosen model or provider works. Optional access does not
block launch.

**Did replacing the grant fix the running agent?** Check **Current run**
in `bay status` or Next open (**p**). For a running or detached Process
Bay configured for OMP or Pi, `bay plan` reports `run_model` instead of
cold `agent_readiness`. `observed` counts eligible model leases and
missing requirements across all operations for that run. A replacement
can be saved for next start while the current count remains zero.
`offline` means networking is off; `unknown` means no reliable reading.
Neither a lease nor a visible reply proves provider success. Inspect
`bay policy runtime --id NAME` and Service routes (**r**) before changing
access. Don't paste a credential into the agent. Rejoining the existing
terminal doesn't reload grants or repeat a request.
Running listeners check both the saved Unix expiry and the elapsed
budget. Sleep counts even if the host corrects its clock backward on
wake. A minimum-remaining window must fit strictly inside **both** limits.

New Process grants also save a boot identity and elapsed cutoff when
approved. Stopping and reopening, or adding another grant, does not
restart that timer. After reboot, or if the clock would give a new run
more time than remains, `bay policy list` reports `withheld` with
`grant_clock` while the saved Unix expiry is still in the future.
Check the host clock. After reboot, revoke the old grant by name and
review a new one. `--expired` and deadline reports use saved Unix times,
not early withholding. Older grants without a boot identity still
use their Unix expiry at cold admission. Revoke and replace them for
the added check. This is not a trusted clock across reboots.

**After restarting the host**, run `bay policy inventory --boot` once
for the registry. `other_boot` identifies grants tied to a different
boot even when `expired` is false. `same_boot` describes only the boot
binding, not whether the grant is usable. `legacy` means the saved
grant lacks a boot identity. Review these independently of Unix expiry.
Each row shows the workspace UUID, operation, boot category and deadline,
without route names, accounts, endpoints or boot IDs. Missing or damaged
policies that cannot be verified appear under `unavailable` and make the
command exit nonzero. Inspect affected UUIDs privately with
`bay policy list --id UUID` before withdrawing or replacing any service.
No credential lookup, provider contact, automatic renewal or WIP check.

A saved all-zero boot ID is malformed, not a legacy grant. Bay refuses
boot-based selection for that workspace rather than hiding the affected
row. A separately reviewed withdrawal by exact route name does not need
the boot ID.

Group checks repeat the time test after scanning the last workspace.
If several models are eligible, at least one must cover the entire
requested window on its own. This checks time, not changes to other
members' settings after their individual inspections.

Service routes samples the run when you open the report, even if another
terminal started or stopped the workspace since the library loaded. Reopen
the report to refresh it. If the run is unknown, saved grants still describe
the next start, not what the agent can use now.

**Compare access with settings.** In the full-size `bay -i` console, open Service routes (**r**), Broker audit (**A**), Sealed inputs (**K**) or Settings (**i**). Press **:** within any of those reports to search just these four read-only views. Enter reads the chosen report again for the same workspace. Esc closes the picker; Esc on a report returns to the library. This does not adopt preferences, grant access or run a peer queue review.

**Which dependency is blocking launch?** On a stopped Process Bay, run
`bay policy required --id limited` or press **r** in the console.
The command reports only required names and operations, not URLs, account
slots or credential paths. `missing` means there is no grant by that name;
`wrong_operation` means the same name is used for another service.
`expired` and `withheld` need a fresh review. `eligible` is a saved
metadata check, not a provider test. Inspect `blocked`, not the exit code:
a completed report can list blockers. No requirements means `{}` and
`blocked: false`, even offline. For a running Bay use `bay policy runtime`.

**For scripts**, `bay policy required --check --id limited` exits silently
with success when every required operation is eligible. A missing, expired,
withheld or mismatched grant, an incomplete inspection, a running Bay or a
VM image returns nonzero. Use the ordinary report on the host for names.
No requirements passes even offline. Optional grants do not count. This
checks saved metadata only: it neither reserves a grant nor replaces the
checks at launch.

**Does this task need a model even if the workspace doesn't?** Add
`--require-model` to a silent check. Bay requires at least one eligible
`model.chat` route **in addition to** all named requirements. This works
even with an empty required list and fails offline. The same time window
applies to both. A different eligible model cannot replace a missing
named requirement. This checks metadata, not a particular provider,
harness installation, subscription or successful inference. It never
contacts a model or changes launch policy.

```sh
bay policy required --check --require-model --min-remaining 600 --id demo
bay policy runtime --check "$run_epoch" --require-model --min-remaining 600 --id demo
```

For `runtime`, the listener checks reported credential bindings again
before returning and evaluates all reported windows against the same
final clock readings. If it detects a change or a window closes during
inspection, Bay discards the sample. Check again before relying on it.

After a controller interruption, even a leftover socket without a scope
blocks `--check`. The ordinary `bay policy required` report still shows
the saved grant states, but `controller_recovery_pending: true` and
`blocked: true` override any eligible rows. The stopped requirements
adapter returns `setup_failed`. Inspect `bay status` before recovery.
These checks never retire endpoints or prevent emergency withdrawal.
If the workspace directory is replaced or controller recovery status
changes during inspection, Bay withholds the result. The stopped
requirements and profile-update adapters also refuse the observation
rather than returning counts for a replacement workspace.

**Will a required grant expire during a long job?** Before starting a
stopped Bay, inspect `bay policy required --min-remaining 1800 --id limited`.
A required grant that is eligible now but expires at or before the reported
`required_through_unix_seconds` is `expiring` and blocks this preflight.
Add `--check` for silent success or a nonzero exit without naming routes.
The window is 0–86400 seconds from inspection, not from a future launch.
Without `--require-model`, optional grants don't count. This does not extend, reserve or renew any
grant. A later withdrawal can still interrupt work.

For a stopped Bay with all required grants eligible, **Next open** and
`bay status` show when the first required grant expires in UTC.
In `bay plan` and `bay status --json` read `first_required_expiry_unix_seconds`.
Optional grants never shorten it. The field is omitted for no requirements,
blocked or unknown access, and running Bays. Do not use a saved replacement
to estimate how long a running job has left.

`bay plan` and full `bay status --json` show `required_routes`: `not_required`, `eligible`, `blocked`, `unavailable` or `not_checked`. The last means the workspace isn't known to be stopped. Saved routes can't tell you what an existing supervisor admitted. **Next open** (`p`) points to **Service routes** (`r`) when a cold launch is blocked. Resolve interrupted exchanges and managed file conflicts first.

Before a fresh launch or new terminal, Bay checks the run's actual broker policy and credential pins. A missing, expired, revoked or wrong-operation route blocks launch even for shell and batch commands. Press **r** in `bay -i` to check saved eligibility without reading credential contents. This does not test the provider. Revocation cuts off requests, not an existing process; reattaching does not reissue a grant. For offline recovery, stop first, explicitly clear the requirements and set `mode = "off"` in private preferences, then review and confirm `bay config refresh` from the host.

The default shell lets you start tools yourself. To stage an approved OMP executable and have Bay select a conversation, enroll a **new** project:

```sh
mkdir "$lab/agent" && cd "$lab/agent"
bay enroll assistant --from . --quiesced --yes --omp-binary "$(command -v omp)" --entry omp -- omp --auto-approve
set -- policy grant-model local --url http://127.0.0.1:8080/v1/chat/completions --model demo --ttl 15m
bay "$@" -n
# After reviewing the destination, scope and duration, enter the plan_id:
read -r plan_id
bay "$@" --confirm "$plan_id"
bay policy list
```

**Fetch one pinned package, not a whole registry.** For a Restricted or Balanced Process workspace, obtain the lowercase SHA-256 from a trusted lockfile or checked release. Use an exact HTTPS artifact URL, not a registry search or redirect. On the host:

```sh
bay policy grant-package tool --url "$url" --sha256 "$digest" --ttl 10m -n
bay policy grant-package tool --url "$url" --sha256 "$digest" --ttl 10m --confirm "$plan_id"
```

In a new run, `curl --fail http://127.0.0.1:48891/tool/package -o tool.tgz` fetches only the approved bytes. Any process in the run may repeat that GET before expiry. The provider sees each request. Bay verifies the complete nonempty response (up to 16 MiB) before releasing bytes. No uploads, credentials, account slots, range requests, redirects, registry discovery, installation or execution. A digest match is not a safety review. Use `bay policy revoke tool` on the host to withdraw the route.

**Reuse a host account without copying a login.** Create `$BAY_HOME/accounts` as a private `0700` directory and a standalone operator-owned `0600` file `work.toml` there. Point it at a synthetic header for testing. The credential file is separate: one `0600` header value, in a private `0700` directory on tmpfs outside Bay, host projects and profile inputs. Do not put the actual value in TOML. Those permissions exclude other accounts, not unrestricted programs under the operator's UID.

```toml
version = 1
operation = "model.chat"
url = "https://api.example.org/v1/chat/completions"
model = "demo"
header = "Authorization"
credential_ref = "/dev/shm/private-bay-example/header"
max_ttl_seconds = 900
```

```sh
bay policy grant-model chat --account work --model demo --ttl 10m -n
bay policy grant-model chat --account work --model demo --ttl 10m --confirm "$plan_id"
```

Repeat the review in each Balanced Process Bay. A slot fixes the URL, header, operation, model and maximum lifetime, not who may use it inside an approved run. Every process in that run can use the route. For Git use `operation = "git.fetch"` or `"git.push"` with an exact `.git` URL, omit `model`, and request `grant-git NAME --operation fetch` or `push` with the corresponding `--account`, lifetime and review. The global 24-hour maximum still applies. Do not combine an account with direct URL or credential flags.

**Short-lived credentials.** Optionally add `expires_unix_seconds` to the
account file, an absolute UTC Unix timestamp in seconds. Use the issuer's
actual deadline or an earlier cutoff. `max_ttl_seconds` still limits each
grant. Both preview and confirmation refuse a lifetime that would cross
the cutoff; shorten `--ttl` and review again. Check
`review.route.account_expires_unix_seconds` when present. A running
lease cannot outlive that deadline. Detaching does not renew it.
WIP publication also needs its full 120-second window at review and
before sending. Suspend counts against that window. For both WIP and
running broker routes, Bay checks the elapsed deadline and any absolute
cutoff before each socket write, including buffered TLS output. A clock
adjustment forward can end access early; moving the clock backward
cannot add elapsed time. Bay cannot recall bytes
already handed to the OS or received by a service. Bay rechecks the
running operation's authority before accepting the server's reply.
If the window ends or access is withdrawn, the attempt can remain
unconfirmed even after the server received the pack. Check the remote
before another upload. A schedule cannot extend the account's lifetime.
Omitting this field does not ask Bay to discover provider expiry.

Changing or removing the binding or header file withholds existing routes; revoke them and review new grants. Bay checks the account file contents as well as its metadata. Older account approvals without a content pin are withheld until revoked and reviewed again. No automatic subscription discovery, login, token renewal or permission transfer. Revoke account-backed routes before reverting to an older controller.

**Missing managed policy body.** A saved approval without its matching
policy is not proof that access was withdrawn. Bay refuses route listing,
broker startup, new grants and operations requiring no saved grants.
After checking the selected UUID, use `bay policy revoke --all --id UUID`
to withdraw all its routes. Review again before granting anything back.
Do not delete the approval record or replace it with a standalone policy.

A migrated microVM or full VM also accepts this local all-route withdrawal;
it does not enable network grants. For an older quarantined registration
with a missing body or empty standalone policy, review `bay trash revoke UUID -n`, then use
`bay trash revoke UUID --confirm PLAN` to clear just the orphaned approval.
This does not restore or purge the Bay. Preview restoration separately.

**Which Bays need attention soon?** `bay policy inventory --expires-within 900`
lists saved grants due by the next 15 minutes, earliest first. Use `0`
for already expired grants or `86400` for the full day. The inclusive
window is in seconds. `as_of`, `through` and `expires` use Unix seconds.
Each match identifies only the workspace UUID, operation, deadline and
whether it has passed. More than one grant may have the same values.
This reads no account files or credentials. It includes withheld grants,
not running leases, independent WIP schedules, Trials or trash.
A nonzero exit with `unavailable` UUIDs means the report is partial.
Account, route, boot and deadline inventories withhold the whole report
when registry ownership, workspace storage or membership changes between
the two inventory checks. Individual grants can still change during a
scan; check `bay policy list --id UUID` before acting.

To check one account slot, route or operation, use one exact, case-sensitive
selector. A direct grant named `work` is not an account reference to `work`.
Use `--operation` to find grants across accounts and direct routes:
`model.chat`, `git.fetch`, `git.push` or `package.download`. Fetch and
push are separate. This filters the report, not the permissions.

```sh
bay policy inventory --expires-within 900 --account work
bay policy inventory --expires-within 0 --route chat
bay policy inventory --expires-within 3600 --operation git.push
```

The report omits account and route names. It still checks every registered workspace
and flags unreadable policies, even when no matches are known. Add
`--desktop` last for a redacted notification. The deadline scan excludes
WIP schedules; use `bay policy inventory --account work` separately for those.

`bay policy inventory --expires-within 900 --desktop` requests at most
one Linux desktop notification for this scan. An incomplete report takes
priority over expired grants, then upcoming deadlines. A clean scan
sends nothing. The notification contains no workspace, account, count,
endpoint, operation or exact time. The terminal still receives the JSON
report. If delivery fails, the command exits nonzero after printing it.
Requires `/usr/bin/gdbus` and an existing session bus at a Unix path.
Bay stops the notification helper after three seconds, including connection setup.
No background service, automatic renewal or withdrawal. Repeating the
command can repeat the alert.

**Clear expired routes only.** Check `bay policy list --id UUID`, then
use `bay policy revoke --expired --id UUID`. This withdraws all routes
whose saved deadlines have passed at execution, not just those expired
when listed. A withheld credential with a future deadline stays saved.
If none match, the command fails without replacing the policy. As with
other partial withdrawals, the policy revision changes; start a fresh
run to use retained grants. This does not cancel WIP schedules.
A policy belonging to another workspace cannot be withdrawn selectively.
Emergency `--all` can still remove it, without writing another UUID's
decisions into this workspace's audit journal.

**Which Bays still reference this account?** Run `bay policy inventory --account work` from anywhere. It checks registered workspaces, not backups, trash or independent registries. `matches` lists UUIDs with one operation and Unix expiry per saved grant, even if expired or withheld. It matches the exact alias, not a route name. It doesn’t open the account binding or credential, print destinations, test access or revoke anything. Look for `unavailable` UUIDs and check the exit status: a partial report exits nonzero. This is a series of observations, not an atomic snapshot. Prevent new grants during a rotation and repeat afterward.

A saved policy naming another Bay's UUID makes the workspace `unavailable`, even if the requested alias does not appear in that policy. Do not treat a partial report as proof that an account is unused. A previous generation of the **same** Bay can still have saved grants to withdraw.

`bay policy revoke --account work --id UUID` immediately removes all routes saved under that exact account name in **one Bay**, even after the binding disappears. It does not revoke at the provider, affect another Bay, or remove a direct route merely named `work`. A missing match is an error. Check `bay policy list --id UUID` after an interrupted response. As with any policy edit, running routes are interrupted; reopen to use surviving approvals.

**Review a route without activating it.** Both `grant-model` and `grant-git` accept `--dry-run` (`-n`). Check the workspace ID, model or repository operation, upstream URL, header type and lifetime. Every process in a run can use its routes. A model can receive project data; a push grant is not branch-limited. Policy changes interrupt existing routes. Stop and reopen to use the new policy. A preview does not contact the upstream or publish an approval. If supplied, the private header file is checked locally; neither its path nor value is printed. The review binds the file reference and metadata, not the secret bytes. Confirmation pins the then-current value for runtime checks.

Repeat the arguments with `--confirm PLAN_ID` instead of `-n`. Lifetime starts at approval, not preview. If the workspace revision, prior policy, reference or route changes, review again. Only direct Balanced model and Git grants without the settings gate can be immediate without either flag. Inspect `bay policy list` before repeating a command after a lost response. `bay policy revoke --all` remains immediate, including during a running session.

**Check scheduled uploads separately.** `wip_schedules` lists matching
host authorizations by workspace UUID and state. `ready` means a timer
may request publication, not that credentials are usable. `paused`
requires fresh approval. Disabled schedules are omitted. A busy or
unreadable shelf appears in `wip_unavailable` and makes inventory exit
nonzero, independently of broker results. Neither route withdrawal nor
emergency stop cancels host schedules. Stop the external timer, run
`bay wip unschedule --id UUID` for each affected Bay, then check inventory
again. Plain Unschedule disables the current policy. For a specific
timer use `bay wip unschedule --id UUID --policy POLICY_UUID` with
`schedule.id` from `bay wip status`. Or copy `id` and `cancel_sha256`
from the same `wip_schedules` row and run
`bay wip unschedule --id UUID --if-match SHA256`. This lets you cancel
from inventory without printing the remote URL or timer UUID. The digest
cannot start an upload. It stays valid across ticks and pauses but not
replacement. Both forms refuse a missing or replaced policy. Retrying
against the same disabled policy is safe.

`bay wip status` and the matching `wip_schedules` row include
`account_expires_unix_seconds` from the approved schedule. It stays visible
if the account is replaced or removed. `null` means no recorded deadline
(older schedule or no expiry), **not** permanent access. The deadline
doesn't extend the grant. Each upload still needs the current approved
binding to cover the full two-minute publication window. Older builds
cannot read a schedule with this new field. Stop external timers before
downgrading; use the writing version for cancellation and inspection.

**Disable recurring uploads in several Bays.** Stop their external timers
first. Select 1–128 distinct full UUIDs from `wip_schedules`, not the
broker `matches` list. Run from the host, even after removing the account.

```sh
bay wip unschedule --account backup "$a" "$b" -n
read -r plan
bay wip unschedule --account backup "$a" "$b" --confirm "$plan"
bay policy inventory --account backup
```

Review each UUID, state and cancellation fingerprint. Reordering the same
IDs is fine. A busy shelf, wrong account, missing or disabled schedule,
replacement or state change refuses the batch before writes. A successful
tick does not change the identity of a ready schedule. The command does
not remove local saves, contact Git, withdraw broker routes or stop a
timer outside Bay. Writes are **not atomic across Bays**. Check `disabled`
and `uncertain`; after any interruption inspect inventory and each affected
`bay wip status --id UUID` before reviewing remaining schedules again.
If the result cannot be printed, the diagnostic gives disabled and
uncertain counts only. Check every selected UUID, even if none were
reported uncertain.

**Withdraw an account from selected Bays.** Copy 1–128 distinct full
workspace UUIDs from inventory. Never use a folder default for this action.

```sh
bay policy inventory --account work
bay policy withdraw --account work "$a" "$b" -n
read -r plan
bay policy withdraw --account work "$a" "$b" --confirm "$plan"
bay policy inventory --account work
```

Review each ID, operation and expiry. Every selected Bay must have a
matching saved grant. A busy, missing or changed policy at confirmation
blocks the whole selection before writes. This does not touch other Bays,
remove the account definition or revoke anything at the provider. Other
grants remain saved, but a policy edit interrupts current routes. Reopen
to use the remaining grants. Publication is **not atomic across Bays**:
after interruption, an `uncertain` result or a lost reply, inspect inventory
again. Never regrant automatically. Review any remaining matches separately.

If writing the confirmation fails, Bay exits nonzero. When stderr still
works it reports counts, not a replacement receipt. Discard partial JSON.
Repeat the original inventory check and `bay policy audit --id UUID` for
each selected Bay. If drain is unconfirmed and you cannot identify the
affected Bays, treat every selected run as affected.

`withdrawn` lists committed withdrawals. `audit_unconfirmed` is the
subset whose journal writes could not be confirmed. `uncertain` means
the withdrawal itself could not be confirmed. Either problem gives a
nonzero exit. Do not repeat a committed withdrawal to repair a log.
`draining` identifies committed changes where Bay couldn't confirm that
all previous local requests had finished. A lock error can also cause this
warning. Those IDs also appear in `audit_unconfirmed`.
Stop the affected run and check the provider for earlier requests.
This applies to a saved grant with a drain warning too: the new policy
is already on disk, but earlier requests may have been delivered.

**Where is a route saved?** `bay policy inventory --route chat` checks
each registered Bay for that exact, case-sensitive name. It lists workspace
UUIDs, operations and deadlines, including expired or withheld grants.
It does not open credentials, check account bindings, scan WIP schedules
or prove the route is usable. A partial report lists `unavailable` UUIDs
and exits nonzero. Repeat after withdrawal; a missing match in a partial
report is not proof that the route is gone.

**Withdraw just one named route.** Use `--route` instead of `--account`
to remove the exact case-sensitive route name, whether direct or backed
by an account. Inspect `bay policy list --id UUID` separately in each Bay:
the same route name can refer to different accounts or destinations.
The preview shows only the selected name, workspace IDs, operations,
deadlines and revisions, not credentials or endpoints.

```sh
bay policy withdraw --route chat "$a" "$b" -n
bay policy withdraw --route chat "$a" "$b" --confirm "$plan_id"
```

Replacing a route between review and confirmation requires fresh approval,
even with the same name. An account approval cannot withdraw a route of
the same name. The same interruption and partial-failure rules apply.
Use `bay policy revoke chat --id UUID` only for immediate withdrawal
of the current route without a reviewed revision.

**Clear grants from other boots.** After `bay policy inventory --boot`,
select only UUIDs with `other_boot` rows. All selected Bays must match.

```sh
bay policy withdraw --other-boot "$a" "$b" -n
bay policy withdraw --other-boot "$a" "$b" --confirm "$plan_id"
```

Check `other_boot_only: true`. This removes matching approvals even if
their Unix expiry is still in the future. Same-boot and legacy approvals
remain saved. A reboot or replacement policy invalidates the review.
This still interrupts **all live routes** in the selected Bays. Reopen
to use retained grants. No WIP schedule or provider account is revoked.
Do not combine with `--expired`, `--route` or `--account`.

**Clear expired grants across Bays.** Use the same review and interruption
procedure with `--expired` instead of `--account SLOT`. Choose 1–128 distinct
workspace UUIDs with expired grants. This includes direct routes and all
accounts, not just the account used for your last inventory.

To restrict cleanup, put `--expired` **first**, then choose one account,
one exact route or one operation. Every selected Bay must have an expired match.
`--operation` covers both account and direct grants across all route names.
Choose exactly `model.chat`, `git.fetch`, `git.push` or `package.download`;
withdrawing expired pushes leaves expired fetches in place.
This removes only that intersection; active grants and unrelated expired
grants stay saved. It still interrupts **all live routes** in each
selected Bay. Reopen to use the remaining grants. A broader withdrawal
needs a separate review, even if its current matches are identical.

```sh
bay policy inventory --expires-within 0 --account work
bay policy withdraw --expired --account work "$a" "$b" -n
bay policy withdraw --expired --account work "$a" "$b" --confirm "$plan"
bay policy withdraw --expired --route chat "$a" -n
bay policy inventory --expires-within 0 --operation git.push
bay policy withdraw --expired --operation git.push "$a" -n
bay policy withdraw --expired --operation git.push "$a" --confirm "$push_plan"
```

For unfiltered expiry cleanup:

```sh
bay policy inventory --expires-within 0
bay policy withdraw --expired "$a" "$b" -n
read -r plan
bay policy withdraw --expired "$a" "$b" --confirm "$plan"
bay policy inventory --expires-within 0
```

Check `expired_only: true` and each operation and Unix deadline. Bay takes
one clock reading for the batch at preview and another at confirmation.
If a new grant expires between them, review again. A Bay with no expired
grants blocks the batch. Unexpired grants stay saved, but existing runs
lose their routes. Reopen to use them. This is local cleanup, not
provider cancellation or a way to extend a grant.

Both batch forms require existing managed approval records. Inventory may
also find legacy standalone policies without an approval head. For those,
inspect the individual Bay and use `bay policy revoke --expired --id UUID`
for expired routes. Do not broaden a failed cleanup to `--all`.

**Inspect broker decisions.** `bay policy audit --id UUID` groups local records by correlation ID in start order. `slot` is the route name, not an account or credential. `approved` records a policy change. `accepted` means the broker accepted an upstream response for processing, not that the client finished reading it or a remote operation succeeded. `denied`, `rejected` and `revoked` are separate decisions. A Trial using delegated access records use on its parent.

`bay policy audit --unknown --id UUID` shows intents with no matching completion, including requests still in flight. Check current grants and the provider before retrying: an interruption may have happened after delivery. An absent log gives an empty list, not proof there was no activity. A damaged, foreign or changing log fails inspection rather than returning a partial report. This local journal is not an independently authenticated record.

To recheck just one operation, copy its `correlation` from that list and run
`bay policy audit --id UUID --correlation CORRELATION_UUID`. Bay validates
the whole journal but prints only that decision as a JSON object. A later
completion can replace `unknown` without repeating the operation. A missing
ID or conflicting record fails without a report. This never contacts the
provider or renews approval.

**A policy change can commit even when its audit write fails.** `grant
saved` means Bay published the grant; use the printed correlation ID to
check its audit and `bay policy list` to inspect current authority.
`withdrawal committed` means the route was withdrawn despite an incomplete
or unconfirmed journal entry. Neither diagnostic implies provider-side
revocation. A failed intent write blocks a new grant before publication.
Bay checks that the same private journal is still present after syncing
the record and its directory, including on later appends. If a journal
was moved during an approval, preserve both the displaced file and any
new journal. Don't overwrite either to make a missing outcome disappear.
An approval or request completion must find its exact intent in the
original journal. Other operations may append in between. A copied
journal cannot receive that completion even if the bytes match.

`bay policy audit --capacity --id UUID` checks the same records without printing routes. JSON reports decision and unresolved counts and bytes used and remaining under the journal's 16 MiB limit. `absent` means no journal, `normal` means more than 2 MiB remain, `low` means 1 KiB to 2 MiB remain, and `exhausted` means less than one maximum-size entry (1 KiB) remains. Smaller entries may still fit. This is not free disk space or a guarantee another request will fit: one operation may need multiple entries. If the broker cannot record intent it refuses the operation. If it cannot record completion, check the provider before retrying. Inspection never rotates, deletes or repairs records.

Press **A** in `bay -i` for a private breakdown of `unknown` without
showing routes. For `unknown_approvals`, inspect current grants before
granting again. For `unknown_requests`, check the provider before
retrying: an operation may still be in flight or already delivered.
Both counts include the entire local journal, not just the current run.

Managed Process listeners live inside the private workspace registry,
outside the project and home. Each model-enabled Trial has its own
listener, not the parent's or a sibling's. On controller loss, Bay
retires abandoned control, batch, metrics and broker sockets after acquiring exclusive
workspace ownership and reconciling the workload. An unreachable
controller with leftover endpoints reports `unknown`, not `stopped`.
Compact status withholds Git results and flags attention. A second Stop
cannot confirm the first one. Unexpected files or links at endpoint names
block cleanup. Inspect them on the host; don't delete the registry or
scan shared temporary directories.

**Clean up without stopping a new run.** For an interrupted host controller,
full `bay status` and **Next open** show `bay stop --id UUID --reconcile`
when Bay can exclusively inspect leftover runtime records. Plan and full
status JSON flag `controller_recovery_pending: true`. This does not prove
the records are safe to remove. The command refuses a busy workspace,
surviving tasks, guest custody, pending settings adoption, migration or
transfer. It never contacts a controller, starts an entry, creates a
checkpoint or repairs history. It retires only a verified empty or absent
scope and recognized sockets. If interrupted, run it again: `retired_scope`
and `retired_endpoints` describe this invocation only. Both false means
nothing remained. Recheck `bay status` and history separately. For a
malformed record, keep the registry intact for inspection.

If you want to end **any** work still running in that Bay, use
`bay emergency-stop --id UUID` from the host. `retired abandoned endpoints
without checkpoint` means Bay held exclusive custody, found no recorded
scope and removed only leftover sockets. This is a successful cleanup,
not proof that an earlier Stop saved anything. Bay checks the whole socket
set before removing the first one. If cleanup itself is interrupted, check
status again. Do not use emergency shutdown as a read-only status check.

**Stop and withdraw access.** Plain `bay emergency-stop NAME` ends the run without a checkpoint but leaves saved approvals available until revoked or expired. Use `bay emergency-stop NAME --revoke` to also withdraw every saved model and Git route for that Process workspace, even when stopped. `bay emergency-stop --all --revoke` sweeps the selected registry, including inactive Process workspaces. Trials are stopped, not separate grant owners. Neither command stops unrelated host agents, sweeps other registries or revokes credentials at their provider.

In the `bay -i` library, press **A** or search **Broker audit** (`audit` in plain mode). This checks the selected Bay's journal on demand without showing route names. Unknown outcomes include interrupted approvals and in-flight requests. Check current grants before repeating an approval and the provider before repeating a request; inspect `bay policy audit --unknown --id UUID` in a private terminal for individual decisions. Missing or unreadable history is not proof that nothing ran.

Press **r** in `bay -i` to review the selected workspace's saved service routes. Check the operation and expiry before opening. This read-only snapshot hides upstream addresses, model identifiers and credential references. A saved grant does not prove the current run can use it. Press **Esc**, then **r** again to refresh.

When a saved grant has expired or expires within the next hour, this panel
counts both groups, including withheld routes. A deadline exactly at the
snapshot time counts as expired. With a matching managed approval, copy
the entire cleanup preview to the host, including the final `-n`.
The panel never withdraws access. Confirming a withdrawal separately
interrupts all routes in existing runs.

**Remove expired grants from one Bay.** In `bay -i`, press **r** for
Service routes. At 60×12 or larger, **x** appears when a managed policy
has expired grants. Review the Bay ID, operations and expiry times.
Esc cancels. A fresh **Y** removes only the reviewed expired grants.
A policy edit or another deadline crossing requires a new review.

**This interrupts all live routes in that Bay**, even ones whose grants
remain valid. Restart to use the remaining grants. This does not revoke
a provider account, recall requests or cancel scheduled Git work.
If the result display fails after approval, Bay exits nonzero and
tries to print the outcome and Bay UUID on standard error. **Do not
repeat the withdrawal based on the exit code.** Inspect `bay policy list
--id UUID` and `bay policy audit --id UUID` first, especially if both
output streams were lost. Plain mode only shows the CLI preview command.

**Why is a saved route withheld?** `bay policy list` reports the first
failed check as `withheld_reason`. The **Service routes** panel and plain
`routes` view give the corresponding next step without revealing paths:

- `workspace_policy`: check for a pending transfer, settings or barrier
  change, or an approval from a different revision.
- `account_binding`: check the host account template and its expiry.
- `credential_reference`: check the temporary file, its owner, directory
  and permissions. A replacement needs new approval.

These checks do not read the header value. Expired grants instead say
`expired`. Fixing one issue can reveal another. Never paste a key into
the workspace to clear a warning.

**What can this run use?** Press **r** in a running or detached
host-managed Bay, or run `bay policy runtime --id demo`. The current
listener and saved grants can differ: after revocation and reapproval,
a saved route may be eligible for the next start but unavailable now.
This query never starts a workspace. No live supervisor or an unreadable
observation is an error, not zero routes.

`enabled: false` means networking is off. `loaded` counts routes loaded
at broker startup. `eligible` counts leases by operation that still pass
expiry and reference checks. `missing_required` gives zero-based indexes
in the approved `network.required` list. `run_epoch` distinguishes
restarts. This is a snapshot, not permission. It inspects file metadata
and, for account slots, nonsecret template contents. It does not read
header values, test upstream access, check audit capacity or prove delivery.
Every use still needs the broker's normal authorization.

For automation, save `run_epoch` from the run you're monitoring, then use:

```sh
bay policy runtime --id demo --check "$run_epoch"
bay policy runtime --id demo --check "$run_epoch" --min-remaining 1800
```

Success is silent and means the **same run** still meets all approved
requirements by metadata. A stopped or replaced run fails, even if the
next run has identical routes. Revoking and reapproving a required grant
doesn't refresh the old listener. A workspace without required routes
passes even with networking off. This is not an Internet or model health
check. Use `bay policy required --check` for a stopped Bay instead.

Before a long task, add `--min-remaining` (0–86400 seconds). Each
required lease on that listener must extend **past** the requested
interval on both the host clock and the run's monotonic clock at
observation. The second example checks for more than 30 minutes.
Without `--require-model`, optional leases don't count. An older supervisor that cannot confirm
the interval fails the check. This doesn't reserve access, renew a
lease or prevent a later withdrawal.

The broker refuses redirects instead of sending credentials to a new destination. Withdrawal interrupts active streams, but cannot recall bytes already sent or undo an upstream operation. Use trusted endpoints only; filtering a literal credential cannot prevent a service from returning a transformed copy.

A grant preview checks the credential reference's location, permissions and file identity **without reading its value**. Only a current confirmation or direct grant reads and validates the header. An invalid header can therefore pass preview but will never activate. Replacing the reference requires another review.

Prevent new launches and grants while handling an incident. Shutdown and withdrawal are separate: Bay still attempts withdrawal if shutdown fails, and a failed withdrawal does not undo shutdown. The sweep refuses to modify unverified workspace policies and continues with other entries. On nonzero exit check both the workload and `bay policy list --id UUID`, resolve any missing or invalid registrations and repeat. This is not a persistent lockout.

Configure the private OMP provider with the sandbox base URL `http://127.0.0.1:48891/local/v1` and model `demo` before opening. The example assumes a trusted compatible host service on port 8080. Your host subscriptions, login databases and home are **not inherited**. `bay entry status` inspects the selection. Bay supplies the session ID or exact resume path; don't add `--continue` to that preset. `bay entry select UUID` chooses existing history; `bay entry reset` forgets the selection, not the transcript.

**Process OMP and Pi:** cold open and **r** in `bay -i` distinguish installed tools from network access. **Staged** means the selected executable is present. **Eligible on next run** describes a host grant, not a tested provider, a matching model, an inherited login or current connectivity. Check the private provider configuration separately. On a stopped Bay, `bay shell --id NAME` skips the configured agent but keeps the approved network policy. If the route is revoked, review it on the host and restart only after approval.

`bay entry status` on a stopped native workspace distinguishes `conversation.last_selection` (the last launch or explicit selection) from `conversation.will_resume` (the result of a cold-open inspection). A native session switch can make them different. A null resume target with `state: "unverified"` is not permission to replace a missing or damaged conversation.

If the selection records load but the resume check fails, `conversation.reason` identifies `missing`, `unfinished`, `ambiguous`, `header`, `directory_changed`, `pointer` or `unavailable`. Read `conversation.guidance` or press **p** in the console. Neither action changes your selection or repairs a journal. If Bay cannot read the selection records themselves, the command fails instead of reporting a resume target.

**Closed Pi before sending a message?** Pi may not have written a journal yet. Bay cannot tell this apart from a lost journal, so it won't create a replacement. Check `bay checkpoint list --sessions --id NAME` and any independent backup. Restore or select an existing conversation if you need it. Only if you want a new conversation, use `bay entry reset --id NAME` on the stopped Pi workspace. That forgets the selection, not the files. It does not reset checkpoint history.

For a small model, an operator can narrow the native OMP preset while leaving Bay in charge of resume. For example, use this entry in the workspace preferences, review `bay config refresh -n` and confirm before the next cold open:

```toml
[entry]
kind = "omp"
argv = ["omp", "--model", "inference/qwen", "--thinking", "off", "--no-tools", "--tools", "write", "--no-extensions", "--no-context-files", "--no-skills", "--no-rules", "--system-prompt-template", "/home/dev/.omp/agent/coding.md"]
```

Supply the reviewed Markdown template in the private OMP home first. This option accepts a single simple `.md` filename there, not a project path. The `--no-*` switches deliberately omit context, including project rules; do not use them if that context matters. A writable private template is not a trusted policy.

For Process OMP, `--no-tools` alone requests no tools. Combine it with `--tools write` to request just the named built-in. Use one comma-separated list from `read,write,edit,bash,grep,find,ls`, without duplicates. The tested OMP build still invoked `report_issue` on a resumed conversation with both flags. Disable its separate AutoQA feature in the Bay’s private `.omp/agent/config.yml` if you want to omit that tool:

```yaml
dev:
  autoqa: false
  autoqaConsent: denied
```

These are harness preferences, **not** security boundaries. They do not grant network access or change the sandbox.

For Process Pi, use `bay enroll assistant --empty --bind . --network off --pi-binary /path/to/pi --entry pi --yes`. Supply a trusted standalone Linux x86-64 executable, not a Node launcher. Bay stages the executable and mounts the Pi session extension read-only. The private Pi home and selection are separate from OMP. The offline terminal drill uses Pi 1.9.1 with synthetic histories; this does not qualify a subscription.

Balanced is a broker, not open Internet. Every process in a run can use that run's routes. Grant Git fetch and push separately; push can affect any ref the upstream accepts. For an authenticated route, `--header Authorization --credential-ref ABS_PATH` references a private operator-owned tmpfs file containing the complete header value. Never put credentials in argv, the project or an export. The approved service must not echo credentials. New grants require a new run. `bay policy revoke local` interrupts outstanding access; it can't undo an operation already sent. Use `--network off` at enrollment for no broker.

### Why does `No_PREDICTION` appear before I type?

OMP 19.8.14 can ask the model to suggest the next message. The
[parser](https://github.com/can1357/oh-my-pi/blob/v19.8.14/packages/coding-agent/src/session/composer-prediction.ts)
recognizes `NO_PREDICTION` as a skip. The mixed-case `No_PREDICTION`
can appear as a suggestion instead. Typing other text replaces it.
It is not a second user turn or a command sent by Bay. Avoid accepting
a suggestion you don't want.

To omit these extra requests, set `composer.predictions` to `false` in
OMP's **private** `~/.omp/agent/config.yml` inside the Bay, not in
`bay.toml`. Merge with any existing `composer` section and restart OMP:

```yaml
composer:
  predictions: false
```

This does not turn off title requests. A single message can still produce
several provider calls. See [OMP's interaction settings](https://github.com/can1357/oh-my-pi/blob/v19.8.14/packages/coding-agent/src/modes/settings.ts)
and the [controlled comparison](../../scripts/rust-composer.py).

### What to keep for an independent OMP recovery

- **Work:** make a stopped, encrypted full export. Verify it with the original unavailable, in a private test registry. A checkpoint alone, Git remote or settings file does not contain a restorable Bay. A full export can include sensitive native plaintext inside the encrypted archive.
- **Keys:** keep the archive key under independent control, separate from the archive and the workload. If you also need a historical encrypted conversation, preserve that point and its **separate session key**. The archive key cannot open the inner component.
- **Tools:** save `bay recipe --id NAME` outside the workspace, the exact approved standalone OMP artifact named by digest, and the trusted Bay installation with its prerequisites. Verify against an independently trusted pin. A recipe identifies bytes, it does not fetch or include them. See [Rebuild a toolchain](#rebuild-a-toolchain).
- **Settings:** preserve the approved nonsecret profile sources, revisions and template files separately. Inspect private startup files before opening the fork. A recovered provider definition is not a grant. Re-establish any approved model endpoint and credential reference on the new host; never copy account databases.
- **Resume:** the [fork](#recover-just-one-group-member) is a new offline identity with a shell. Reinstall tools, review the new entry and network settings, approve the minimum route, and select an existing native ID or [import a fresh one](#encrypted-conversation-checkpoints). Test it before retiring the source. A fork is not ownership transfer.

### Reproduce the private OMP pilot

Use a dedicated unprivileged test login and independently reviewed executables from paths controlled by the operator or a trusted administrator. The runner creates isolated files and a private Herdr session, **not** a separate OS identity. Do not use real keys or accounts.

Use the **host** build of OMP. The runner uses `readelf` (binutils) to check for a missing program loader before opening Herdr or starting a model. A musl build intended for an Alpine guest won't run in a glibc-only Process environment. This check does not verify the binary's origin or its other library dependencies.

Use the [extracted host](#build-a-private-preview-kit), a trusted standalone OMP executable and a private copy of the [lab fixtures](../../tests/e2e/lab.py). The fixture root must contain `bin/herdr`; `--qwen` also needs `llama/llama-server`, its libraries and the pinned `cache/qwen-verified.gguf`. Use Linux x86-64 with `libseccomp.so.2`, Git, Python and the Process prerequisites above. Do **not** substitute your normal Herdr socket or agent home. The scope caps the entire experiment, not each Bay.

```sh
export BAY_E2E_FIXTURES=/absolute/path/to/fixtures
systemd-run --user --quiet --scope -p MemoryMax=5G -p MemorySwapMax=0 -p TasksMax=512 -p CPUQuota=400% \
  python3 -IB scripts/rust-daily.py --bay "$preview/bay" --omp /absolute/path/to/omp --qwen
```

[The runner](../../scripts/rust-daily.py) creates disposable data, denies selected prerequisites in child processes, kills its own verified controller and removes its synthetic source and registry before testing recovery. It never needs a personal repository or credentials. Without `--qwen` it exercises real terminals, tools and history with a scripted model endpoint only.

The pilot needs writable `/dev/shm` (tmpfs) for temporary synthetic header values and `curl` in the Process toolchain. It rotates one input and revokes another while OMP is attached, checking both the visible response and the private upstream request count. Editing broker policy invalidates the running broker's pinned revision. Start a new run to use the new policy.

`--qwen` adds arithmetic and a coding task. A private lab adapter translates the pinned model's fenced JSON into an OMP function call only for `write` targeting `triple.py`. It does not supply the implementation. The runner compares the model source with the resulting file, checks for unrelated changes and revokes both routes before testing the function **inside Bay**. This adapter is not a general-purpose way to run model output. See [evidence and exclusions](../acceptance.md#private-process-draft-pilot).

The pilot also runs a private smart-HTTP Git server. It needs Git's `http-backend` and a disposable bare repository, which the runner creates. No remote account or real token is used. On a Balanced Draft, fetch and push are different permissions. Granting one does not authorize the other. A push grant authorizes the repository operation, **not** just a branch or a reviewed diff; keep push disabled unless all processes in that run should have it.

**Native tool calls.** Replace `--qwen` in the command above with one of:

- `--native-tools`: the 0.5B fixture with required tool choice and a tool-call prefix. The model supplies the arguments; the server response goes to OMP unchanged.
- `--auto-tools`: the same small fixture with automatic choice. Text that merely describes a call fails the drill.
- `--qwen3 /absolute/path/to/Qwen3-1.7B-Q8_0.gguf`: use the [official pinned weights](https://huggingface.co/Qwen/Qwen3-1.7B-GGUF/tree/90862c4b9d2787eaed51d12237eafdfe7c5f6077) instead, with automatic choice, an 8,192-token context and reasoning off. The lab verifies SHA-256 before serving the model.

Both automatic modes use a short OMP prompt template and disable project context, skills and rules discovery. The task explicitly requests a file and exposes only `write`; the proxy neither forces a call nor translates the response. This checks whether a native call actually runs, not selection among several tools. The separate conversation test uses scripted replies, synthetic sibling turns and OMP 19.7.1's interactive `/tree` picker. It verifies which turns OMP sends after controller loss and after Stop followed by `bay open --id` outside the binding.

**Daily qualification.** Add `--daily-v3` to the `--qwen3 MODEL` invocation. This keeps the original parent arithmetic prompt, captures both parent and nested upstream streams, and prints one JSON score per arithmetic turn. `model_correct: false` records a model error even if the run exits successfully. A score is not a whole-run verdict. Both agents must produce one complete numeric response matching the native journal and displayed result. Strict coding, independent execution and cold recovery remain required. Without a scenario flag the historical exact-answer control still fails on wrong arithmetic; `--daily-v2` retains the shared calculator template and exact-answer checks.

For the [six-control card](../planning/daily-agent.md#d6-daily-use-decision-and-staged-adoption), use fresh `bay-daily-2` receipts throughout. The runner compares kernel, architecture, Python version, local inference libraries and the build tools used for the C tasks. The continuation header records six random branch multipliers, not the conversation. Old receipts cannot be mixed in. An unsuccessful helper shutdown, a surviving monitor or a late scope OOM prevents a pass. Cleanup status is separate from admission.

**Independent terminal drills.** Run one flag per fresh scope, never in a personal Herdr session. For three workspaces use the same lab command with `-p Delegate=yes -p MemoryMax=10G -p MemorySwapMax=0 -p TasksMax=2048` instead of the single-Bay scope settings. Stop on a reserve or pressure refusal. Do not wrap the lab in `bay-delegate`. Replace `--qwen` with one of:

- `--reattach-only`: real OMP with a scripted stream. Drop an active client, rejoin without resizing, check the composer and title, switch journals, Stop and reopen cold.
- `--tabs-only`: three independent OMP terminals, two originals, separately authorized requests. Cold reopen all three; revoke one route mid-reply, require the interrupted record to survive Stop and encrypted import, and let the other two finish.
- `--tabs-stop-only`: instead of revoking, stop a Bay while its request is still authorized. Require the upstream to disconnect without a false success. Unjournaled output need not survive. All three PTY drills require `pyte` (tested with 0.8.2) in the Python environment.
- `--tabs-model-only --qwen3 "$gguf"`: three tabs in a private Herdr client (requires `pyte`), one local inference slot. Hold the first request from each harness until all three have arrived. Forward the primary turns to llama.cpp; answer only ancillary title and composer requests with fixtures. Check default and explicitly renamed tabs separately. Compare provider output, native journals and rendered answers. After Stop, replay the same payloads directly and report arithmetic accuracy separately. This does not measure parallel token generation or validate how the prompts were constructed.
- Add `--created-tabs` to `--tabs-model-only` for a separate check: preserve the first pre-named tab, label two tabs at creation, rename one during its response and verify all three labels after completion. The lab uses only its own private session.
- `--write-only --qwen3 "$gguf"`: one confined edit. Require a matching tool receipt, independent file inspection and held-out execution. Verify the original and external canaries separately.

### Gents as a private node

For a repeatable foreground server, first stage the approved stock Gents
rc8 executable and initialize the node **once**, then configure a named
preset. This keeps the default shell available when you do not need the
server. The fixture below uses no model and no host credentials.

```sh
bay enroll assistant --empty --network off --gents-binary /absolute/path/to/gents --yes
bay exec assistant -- /opt/bay/bin/gents init --node-name assistant --model-name offline
```

Append to the workspace's host-managed `bay.toml`:

```toml
[entries.node]
kind = "exec"
when = "cold-open"
argv = ["/opt/bay/bin/gents", "server", "--http-addr", "127.0.0.1",
        "--http-port", "19191", "--p2p-transport", "none",
        "--store-memory", "desktop", "--bash-mode", "off"]
```

```sh
bay config refresh --id assistant -n
bay config refresh --id assistant --confirm "$review_id"
bay open assistant --entry node
# After losing or detaching the terminal:
bay terminals assistant
bay open assistant
```

Check the **node** preset before rejoining. A warm Open attaches to
the same foreground program. **Ctrl+C interrupts the node**; it is not
Detach. Even when the terminal client exits successfully, the command
receipt can show signal 2. `cold-open` allows repetition after a clean
exit and Stop, not after interruption. After Stop, inspect the receipt
and node state before deliberately allowing another launch:

```sh
bay entry list --receipts --id assistant
bay entry reset --entry node --id assistant -n
# Only after checking what ran and which aliases share this claim:
bay entry reset --entry node --id assistant --confirm "$plan_id"
bay open assistant --entry node
```

Do not initialize the identity again. This is an executable preset, not a conversation
adapter. Loopback belongs to the confined process, not the host. Do not
assume a separate terminal has network access to that listener.

In a [dedicated guarded scope](#guarded-development-rehearsals), use
`python3 -IB scripts/rust_rehearsal.py gents-entry --bay target/release/bay
--gents /absolute/path/to/gents`.
The rehearsal keeps the empty supervisor alive for explicit Stop.

Enrollment stages the executable without starting a node, installing
services or copying a host identity. Gents owns its managed JavaScript
engine; no standalone Burn runtime is installed or granted extra authority.

To reproduce the offline node lifecycle and independent grader check, use the approved [Gents v1.0.0-rc8 Linux CLI](https://github.com/gents-ai/gents/releases/tag/v1.0.0-rc8) and [Engineer archive](https://codeload.github.com/gents-ai/engineer/tar.gz/14c54723a2b162c77ccaca9398efc5115c65b340). The archive is pinned; pass it without unpacking.

```sh
systemd-run --user --quiet --scope -p MemoryMax=3G -p MemorySwapMax=0 -p TasksMax=512 \
  python3 -I scripts/rust-gents.py --bay target/release/bay \
  --gents /absolute/path/to/gents --engineer /absolute/path/to/engineer.tar.gz
```

This checks unique node identities, crash recovery and refreshed private GraphQL endpoints. A separate Draft validates 10 delegation cases (no vectors supplied) and 12 workflow recovery cases with 152 grader vectors. These are **not** model scores. The command does not replace the native Gents evaluation launcher, give a host grader access to the Trial network or copy the grader suite into either subject.

## Try changes without sharing a home

`--from latest` means the newest retained checkpoint, **not** unsaved
files. Check `point` and `digest` in the preview. If another save arrives
before confirmation, review again or name the earlier retained ID.
Bay verifies the selected checkpoint, not every older manifest. A missing
newest manifest never causes fallback. Use `bay checkpoint verify --all`
to check the rest of the history.

**How long does a stopped Trial last?** Stopping does not pause its
lease. New Trials record both a Unix deadline and a Linux boot-time
limit. On the creating boot, the earlier limit wins across separate
commands, including after suspend or a wall-clock correction. Running
adapter commands also check the wall deadline on wake. A forward clock
correction can shorten a run; a rollback cannot extend the deadline
already admitted for a command, transfer, Import or Compare. Inspect,
List and the parent inventory show the effective Unix expiry at observation
time; it can move earlier as the clock changes. The private boot binding
is not part of these reports. After reboot, or for an older Trial without
a boot limit, only the saved wall deadline persists. This does not protect
against changing the clock across reboots. Keep the host clock accurate.
Older strict readers cannot load new Trial records; finish or discard
these Trials before downgrading. Expiry does not remove the files.

For adapter transfers, Bay checks the lease again after staging an
upload and immediately before renaming it into place. Expiry at that
point gives a `timed_out` receipt without publishing the destination.
A download that expires during collection returns `policy_denied`
without a manifest or bytes. These checks do not undo a rename already
started or retract a reply already released to the pipe.

A registry holds at most **16 retained Trials**, including expired or
promoted ones until discard. This is a registration limit, not a safe
concurrency estimate. Preview checks before reading inputs; confirmation
checks again under the registry lock. At capacity use `bay trial list`,
then review `bay trial discard UUID -n`. No automatic eviction.

For automated provisioning use a fresh operation UUID. A workspace ID
stays reserved through quarantine and permanent removal. Pending Trial
promotions keep their own destination UUID. A discarded Trial ID cannot
be reused for enrollment. If an older enrollment review collides, obtain
a fresh preview rather than removing registration records.

**Create exactly one named attempt across retries.** Choose and save a
fresh version-4 UUID before previewing. This ID becomes the Trial UUID,
not a task run ID. Include it in both commands:

```sh
attempt=$(uuidgen -r)
bay trial create --id "$parent" --operation "$attempt" --path src -n
bay trial create --id "$parent" --operation "$attempt" --path src --confirm "$plan_id"
bay trial inspect "$attempt"
```

If the receipt is lost, repeat the **same confirmation**, not a new
preview. A matching retained Trial returns its original UUID without
resetting its files, reselecting `latest` or renewing its lease. A changed
request or a discarded UUID cannot create a replacement. Keep the parent
available and stopped. This host operation does not authorize automatic
disposal. Without `--operation`, each confirmation creates a fresh Trial.

**Bound a command and recover its outcome.** Choose a fresh run UUID
before execution when you may lose the terminal. Without `--operation`
Bay generates one. Receipts live with the Trial, not the parent.

```sh
run_id=$(uuidgen)
bay trial exec "$attempt" --operation "$run_id" --timeout-ms 10000 --output-limit 65536 -- bash -c 'wc -l src/lib.rs'
bay trial receipt "$attempt" "$run_id"
printf 'sample input\n' | bay trial exec "$attempt" --stdin -- wc -c
```

Commands get immediate EOF by default. `--stdin` explicitly passes up to
8 MiB of binary data from a pipe or redirected file. This discloses those
bytes to the command; don't pipe credentials. Bay waits for EOF before
admission, outside the command timeout, without reserving a run or
holding the Trial open. A terminal or an oversized input is refused.
The receipt records input length; the operation digest binds the bytes.

`--timeout-ms` accepts 1–300000, default 300000. The earlier of the run
deadline and Trial expiry wins. During admission Bay translates the
remaining lease once to Linux boot time. Checking the selected tools
does not restart that clock. Persisting the initial running receipt,
command setup and time suspended count
against the active execution deadline. Bay checks again before spawn
and on waking from pipe waits. This is supervised cleanup, not a
real-time guarantee that no instruction can execute after expiry.
An expired operation can leave files; inspect the receipt before retrying.
`--output-limit` bounds each captured
stream separately (0–8388608 bytes, default 8388608). Bay keeps draining
excess output and reports truncation as failure even for exit code zero.
These are not disk or RAM quotas. The receipt shows state, exit, signal,
truncation and measured usage, not the command or stream contents. It
does not replay output. A recorded operation cannot run again in that
Trial. A missing receipt is not proof that a command never started.
Inspect the private files before deciding whether to use a fresh ID.

From another host terminal, `bay trial cancel "$attempt" "$run_id"`
targets only that operation. `requested: true` means the request was
recorded, not that the worker stopped. Check `bay trial receipt` again.
A racing command can still finish normally. `requested: false` reports
the observed state without cancelling a newer run. `lost` means the
writer disappeared without a final receipt, not that its writes were
undone. `cleanup_pending` requires recovery before reuse. Check the
Trial files and preserve the receipt before discard.
A command can exit normally and save a checkpoint yet still report
`cleanup_pending` if an endpoint remains. Keep that checkpoint. Recover
the Trial before reuse rather than repeating the command.

To run a staged harness in a Trial, add `--tool gents` (or `omp` or `pi`) to **both** creation commands. Review the exact SHA-256 in the preview. Bay copies a pin, not the executable or the parent identity. A parent update does not change an existing Trial. Omit `--tool` to grant no staged binaries. Promotions copy project data only; install any required tools separately.

For a stopped **Process** parent, select the checkpoint inputs explicitly. Each Trial receives a different UUID, a private copy of the selected project data, an empty home and, by default, no grants or network. It never runs the parent's entry command. Review the selected manifests, including ignored files, before confirmation.

Preview verifies the whole checkpoint and reports `input_files` and `input_bytes` from its manifest without extracting files. These count regular files and their logical bytes, not allocated disk space or the Trial's own Beginning checkpoint. Only after confirmation does Bay extract the selected non-hidden top-level files and directories into private staging and compare them with the review. The total file payload is limited to 8 MiB. Hidden descendants and symbolic or hard links are refused, even if a hard link's other name is outside the selection.

```sh
bay trial create --from latest --path src --path Cargo.toml -n
attempt=$(bay trial create --from latest --path src --path Cargo.toml --confirm "$plan_id")
bay trial list
bay trial inspect "$attempt"
bay trial exec "$attempt" -- bash -ec 'printf "%s\n" reviewed > result.txt'
bay trial compare "$attempt" --path result.txt
bay trial import "$attempt" --path result.txt -n
bay trial import "$attempt" --path result.txt --confirm "$import_id" --receipt
```

**How much space will a Trial add?** Before confirming Create, read
`storage.working_file_bytes` and `storage.beginning`. Each writable file
needs its own copy. The new Beginning can reuse identical content within
that Trial, but cannot count on its parent's object store. `estimated_bytes`
sums the two estimates before compression, rounded to filesystem blocks.
`low_after` warns about low projected space or inodes. This is not a
reservation: metadata, private home, logs and later edits are extra.
Bay checks working-file space again before staging. Free-space changes
alone do not invalidate your approved input selection.

`bay trial promote UUID --name NAME -n` gives the same breakdown for
the **current** Trial project, including generated and ignored files.
A duplicate file increases the working estimate but adds no second copy
of identical content to Beginning. A hard link to an existing file adds
neither file bytes nor another working inode. Reflinks and sparse files can make
the actual copy cheaper. The estimate is advisory, not a requirement
for that much free space. A changed project or different registry,
workspace storage or registration directory needs a new approval.
Bay checks the Trial deadline after syncing the staged Draft and before
publishing it. If publication already happened, keep the original
confirmation for receipt repair, not for another promotion.
Repair checks the locked registry directory and syncs the registration
again even if its marker already exists. If that fails, keep both the
Trial and published Draft until you have verified storage and recovery.

**Compare before importing.** With the Trial and its original Draft stopped, `bay trial compare UUID --path src/lib.rs` shows size, mode and digest at creation (`base`), in the parent now (`draft`) and in the Trial (`result`). A missing file is `null`; a missing containing directory or an unsafe path stops the comparison. Select a shared file or an actual Trial result. A new top-level result that collides with an unshared Draft file is refused without reading that file. `unchanged` means all three agree. `matched` means both sides made the same change. `parent_changed` and `trial_changed` identify a one-sided edit; `conflict` means the two edits differ. This inspection grants no approval. A deleted file cannot be imported as a deletion.

Add `--text` **only in a private terminal** to include all three escaped contents, including any private changes made in the parent. Each file must be UTF-8 without NUL and at most 64 KiB. Compare before lease expiry or promotion. This uses the Trial's own Beginning, not a rolling parent checkpoint.

**Two attempts, one decision.** Run
`bay trial compare "$left" --sibling "$right" --path work` to compare
both outcomes with the same current Draft and base under one set of
locks. Both attempts must be distinct, unexpired and unpromoted, from
the same parent policy and checkpoint, with matching inputs at this
path. A new unshared file must exist in both attempts. `sibling.state`
classifies the second result against the Draft, while `sibling.agrees`
compares the two results, including mode and deletion. The two can both
say `trial_changed` and still disagree. No content crosses between
Trials. Import one result separately; review again before using the other.

Repeat `--path` for up to eight distinct files to review related edits
while both workspaces stay stopped. A single path returns one JSON object;
multiple paths return an array in the order requested. `--text` applies
to **every** selection. If any file fails review or the lease expires
during comparison, Bay withholds the entire report. Import still requires
a separate review for each file.

```sh
bay trial compare "$attempt" --path src/lib.rs --path src/tests.rs
```

A pending custody transfer on any participant blocks comparison. Bay
releases all participants before writing the report. Create, Import,
Promote, Discard and cleanup also release their locks before printing
previews and receipts. A slow reader can see an older snapshot. Check
the UUID and preview again after intervening work. Receipt delivery is
not a lock on the resulting files.

Use the `plan_id` from each separate preview. A new latest point invalidates an earlier approval. Once created, a Trial has an independent Beginning; rotating the parent history does not invalidate it. `import` accepts one regular file into a stopped Draft. For example, after selecting `src`, use `bay trial import "$attempt" --path src/lib.rs -n` to review just that file. An existing file must still match the shared input, including its permissions. A new file must be absent from the parent and either at the project root or in a directory shared at creation and still present. Hidden components, links and newly created directory trees are not imported. Promote instead to keep a larger result or work from a Live parent.

Import preserves the reviewed file permissions, including executable bits. Bay stages the result under the parent's recovery journal and checks expiry immediately before replacing the Draft. If interrupted, run `bay checkpoint receipts` on the stopped parent before retrying. A committed import has a `trial:UUID` source and an Undo ID. Nothing reaches the original without Apply.

**Keep both versions.** When the Draft has moved on, supply a new
filename, not a path. This example creates `src/alternative.rs` in the
Draft. It never replaces `src/lib.rs`, changes the Trial or touches the
host original. The new name cannot be hidden, already occupied, or an
original shared input, even if that input was later deleted. Review the
source and `result.path` before confirming. To reverse the import, use
the receipt's `undo_preview` and review its effects first.

```sh
bay trial import "$attempt" --path src/lib.rs --as alternative.rs -n
bay trial import "$attempt" --path src/lib.rs --as alternative.rs --confirm "$plan_id" --receipt
```

`import` checks retained parent manifests and Undo records before staging
the file. Repair missing history before trying again. Add `--receipt`
only at confirmation to get `parent`, `trial`, `result`, `undo_receipt`
and `undo_preview` for the exact exchange. Without it stdout stays a
file bundle (`path`, `entries`).
If output fails after commit, stderr gives the same Undo preview. Do not
import again. If the reply was lost entirely, inspect `bay checkpoint
receipts --id PARENT_UUID` for `trial:TRIAL_UUID`. Verify the change:
several imports can have the same Trial as their source.

To keep an independent Draft instead, or discard the Trial:

```sh
bay trial promote "$attempt" --name alternative -n
bay trial promote "$attempt" --name alternative --confirm "$promotion_id"
bay trial discard "$attempt" -n
bay trial discard "$attempt" --confirm "$discard_id"
```

Promotion preserves the whole current project in a new offline Draft, not the Trial home or running processes. It blocks further execution in that Trial. Retrying the same promotion or discard confirmation does not duplicate the action. Discard removes only that attempt. If cleanup is interrupted after retirement, repeat the original discard confirmation. A missing entry in `bay trial list` alone does not prove cleanup finished. Each registry admits at most 16 retained Trials. `--ttl` is seconds (default 3600, maximum 86400); expiry cuts off execution, not storage. Inspect and explicitly discard expired or failed attempts. This is not a disk quota or automated cleanup service. The host adapter accepts the Trial UUID for bounded tasks, transfer, receipts and cancellation; it is not a delegated controller for an untrusted agent.

**Lost the run ID?** `bay trial operations UUID` lists operation IDs,
observed states, exit codes, signals and output truncation, not commands
or output. Use `--limit 1` through `--limit 64` (default 32). Pass a
non-null `next_after` as `--after RUN_ID`. IDs sort by UUID, **not time**.
Each page is a fresh directory scan: restart from the beginning after
concurrent work. `unavailable` means Bay couldn't read a matching receipt,
not permission to replay. Use your own `--operation` for a run you must
identify unambiguously. The list includes adapter operations too.

**Interrupted Trial execution?** Read `bay trial receipt UUID RUN_ID`
for the interrupted operation, not a later blocked submission.
In `bay -i`, select the parent and press **t** (`trials` in plain mode).
For up to four operations per child the view shows IDs and outcomes,
including exit codes, signals and truncation. Larger sets show the
child's `bay trial operations` command rather than guessing which ran last.
**Recovery pending** includes the host command for just that child.
**Busy or unknown** does not suggest interrupting a possibly active run.
`trial inspect` and `trial list` show a `recovery` command for abandoned
runtime files or interrupted history. They don't perform recovery.
An abandoned socket alone blocks adapter inspection, download and new
work before operation registration. Prior receipts remain readable. An
`unknown` state without a command can mean the child is busy or Bay
couldn't inspect its history. Don't treat that as permission to retry.
A `lost` receipt doesn't mean the command did nothing. If a new operation
reports `CleanupPending`, run `bay trial recover UUID` on the host. This
takes exclusive child ownership, retires abandoned sockets and scope,
finishes pending history cleanup and verifies retained checkpoints.
It refuses a busy child. A stopped result doesn't establish command
success or renew access. Compare the private result before deciding
whether to submit a new operation. Recovery doesn't change a lost receipt.

**Lost the discard confirmation?** Run `bay trial cleanup` on the host. It lists only UUIDs with private files still awaiting deletion after retirement. It does not list expired active Trials, completed discards or approval tokens. Review one with `bay trial cleanup UUID -n`, then run `bay trial cleanup UUID --confirm PLAN`. This authorizes removing **everything left under that retired root**, not a snapshot of individual files. It requires a valid local receipt and no active registration. If interrupted again, list and preview again; the original discard confirmation still works after completion.

**Find a parent's Trials.** Select the parent in `bay -i` and press **t** (lowercase), search `:trials`, or enter `trials` in `--plain`. The snapshot lists retained attempts by lease deadline, with their UUID, base checkpoint, input and tool counts, requested network and any promotion ID. It hides input names and model addresses. A lease deadline is not permission to run. Expired and promoted attempts still occupy space until discarded. Use `bay trial inspect UUID` in a private terminal to review the full metadata.

**Interrupted while creating or promoting?** First check `bay trial list` and `bay list --json` for a published result. Then use `bay trial cleanup --staged` to list inactive staging attempts. The staging UUID is **not** the destination UUID. Review `bay trial cleanup --staged UUID -n` and confirm with `bay trial cleanup --staged UUID --confirm PLAN` to remove that attempt’s remaining private copy, not a published result. If interrupted again, preview again. Active copies are locked. Unmarked, replaced or otherwise unverified directories are preserved; this command never sweeps old `.attempt-*` paths. Staging is temporary storage, not a checkpoint or a resume mechanism.

**Promotion recorded but the Draft is missing?** `promoted` is a safety
fence, not a health check. A destination directory, registered identity
or local promotion marker blocks further work in that Trial. Inspect
`bay status UUID` for the destination separately. Keep both records
and recover the original Draft; never erase a marker to restart a child.
If publication succeeded but the final receipt was lost, repeat the
original promotion confirmation against the intact, stopped destination.
Both receipt repair and Trial discard require the promoted Bay to be
idle with no unresolved controller endpoints or pending transfer.
Neither command cleans up a controller or completes a transfer for you.
Bay checks its registered identity, the saved Trial ancestry and the
currently protected checkpoint before restoring a missing receipt. A busy
or damaged checkpoint blocks the retry. This does not compare or overwrite
later edits in the promoted project, or verify every other retained save.

**Where did this Draft come from?** Run `bay trial ancestry WORKSPACE_UUID`
with the promoted workspace's UUID, not the temporary Trial's. The local
receipt survives renaming and Trial discard. It reports the Trial and
source Bay UUIDs, original checkpoint ID, manifest and policy digests,
input and tool counts and whether model access was requested. No input
names, commands or route details are printed. From the promoted row press
**t** (`trials` in plain mode) for the source IDs. These are local records,
not proof of current contents, access or a backup. Neither source needs
to be running or even retained.

**Discard after promotion.** Preview again on the host. The original
discard approval and an adapter's `dispose` no longer authorize removal.
Stop the promoted Bay first. The new review identifies the verified
protected point, its history and manifest digest. A missing receipt,
quarantined destination or damaged protected point blocks discard:
repair the receipt or recover the Bay first. You can restore a quarantined
promotion, but cannot quarantine or purge it while its Trial exists.
If it has unfinished work, use `bay trash recover UUID -n` instead of
Restore and finish recovery in the active library before trying again.
Resetting its history invalidates the discard review even when both
protected points are called `origin`.

**How much storage is left behind?** In `bay -i`, select the parent,
press **t** then **s**. In the line console type `trials storage`.
The scan includes retained attempts, even after promotion or expiry.
Busy or incomplete measurements show **Unknown**, not zero. Esc cancels
a running interactive scan. Staging and retired remnants are separate.

For a single private directory use the UUID from the corresponding list,
not the parent ID.

```sh
bay trial storage "$attempt"             # stopped Trial, even after expiry
bay trial storage "$retired" --retired   # from bay trial cleanup
bay trial storage "$stage" --staged      # from bay trial cleanup --staged
```

The staging estimate includes the lease directory even if the payload
was published. `size` counts apparent and allocated bytes, including
directories. Hard links count once within that tree. Symlinks count as
links, not their targets. `null` means the scan could not finish safely,
not zero. `reclaimable_bytes` is unknown because blocks may be shared.
No cleanup runs, no approval is issued and no file names are printed.

**If output fails after a Trial operation**, the error gives the committed
UUID. Inspect a newly created Trial with `bay trial inspect UUID`; repeating
Create without `--operation` makes another attempt. For an import, the UUID identifies the parent:
use `bay checkpoint receipts --id UUID` before doing anything else. For
promotion it identifies the new Draft. Check `bay status UUID` or repeat
the same promotion confirmation to recover its ID. An expired Trial cannot
start a new promotion. An already committed promotion can still return its
original ID. Discard remains available after expiry.

### Give one Trial a local model

Use a balanced Process parent with a trusted Chat Completions server on `127.0.0.1` and no credentials. Approve a short-lived route in the parent, then review the exact model, URL, discovery scope and expiry with the selected inputs and tools:

```sh
bay policy grant-model local --model qwen --url http://127.0.0.1:8080/v1/chat/completions --ttl 15m
bay trial create --path src --tool gents --model local -n
attempt=$(bay trial create --path src --tool gents --model local --confirm "$plan_id")
bay trial exec "$attempt" -- gents init --node-name test --model-name qwen \
  --tool-package minimal --backend-preset llama-cpp --openai-wire-api chat-completions \
  --inference-url http://127.0.0.1:48891/local/v1
bay policy revoke local
```

`--model` names the **parent route**, not the model ID. Every process in this Trial can send project data to that service. The broker also checks the local server's `/v1/models` endpoint for Gents readiness, returning only the approved model ID, not the rest of the catalog. Keep the loopback port under your control. Other grants, credentials and direct Internet access stay unavailable. Replacing the parent policy or changing its approved configuration invalidates the selection, even if you later restore the original text. Revoke before shutting down the service. After revocation, create a newly reviewed Trial to run again; you can still inspect and discard the old one. Promotion never carries the route into the new Draft. Trusted adapter clients must negotiate `trial_model` and pass `model: "local"` alongside the reviewed `provision` fields.

## Check for recovery alerts

Run `bay desktop alerts` on the host for a one-time count, or add
`--notify` to also send at most one generic Linux desktop notification.
The command does not subscribe to events or launch a service. Repeat
checks can repeat a warning. Nothing is sent for a clear scan.

Use `bay desktop alerts --profiles` to count Bays where a followed
publication differs from an approved pin (`profiles.changed`) or a
followed head could not be checked (`profiles.unavailable`). Both can
apply to the same Bay. An unreadable workspace may not contribute to
either; check top-level `unavailable` and the exit status. Fixed pins
don't need the catalog. This checks saved approvals, not running processes,
unpublished edits to tracked sources, or pending settings. It never installs
updates. To identify affected Rust Bays without preselecting a group, run
`bay list --profile-review` or `bay list --profile-review --json`.
This is a fresh scan, not a lookup of the earlier alert. Each matching
UUID reports **channel** counts; JSON also includes the saved generation.
Unreadable approvals have null counts and generation. Incomplete scans
return nonzero even when some changes are known. An empty successful
result means no followed updates were found. No Git or runtime probes.
Use `bay profile status --updates --id UUID` for private details after Stop.

Use `bay desktop alerts --retention` to check all registered Bays before
a round of saves. The optional `retention` block counts **Bays**, not
checkpoints or unique chats:

- `count_expiry`: one more rolling save would retire at least one point.
- `session_expiry`: at least one of those points includes an encrypted conversation.
- `byte_budgets`: a storage ceiling could retire more than the count predicts.

Add `--notify` to request a generic reminder for `session_expiry`. This
reminder has lower priority than all other alerts. A files-only expiry
or a budget alone does not trigger it. The scan cannot reserve a slot.
Review individual losses with `bay checkpoint -n --id UUID` and pin
anything you need to keep. If `unavailable` is nonzero, the counts
are partial; a zero does not clear every Bay.

Use `bay desktop alerts --wip` for an offline Git recovery check. It reads
and hashes the latest bundle for each registered Bay, so large shelves
can take time. Combine with `--retention` or `--notify` in any order.
The optional `wip` counts trigger a generic recovery warning:

- `missing_baseline`: local records remain but the latest save is missing.
- `latest_unconfirmed`: the last attempt for the current save lacks an
  acknowledgement. Check the remote before sending again.
- `paused`: a recurring upload policy is paused.

Press **W** in `bay -i` for individual results. No shelf is normal.
Unreadable, busy or inconsistent records contribute to `unavailable`.
This does not examine current edits, older sends, account readiness,
timers or remote state. Zero warnings do **not** mean work was uploaded.

Counts are per workspace and can overlap. `low_space` uses the checkpoint
filesystem warning threshold (below 256 MiB or 256 available inodes).
`incomplete_saves` flags any incomplete conversation among the latest
five retained points. `attention` covers a supervisor problem or guest
recovery notice. `handoffs` counts pending terminal control requests,
not agent prompts. `unavailable` means a check was busy or could not be
completed. Review `bay -i` before acting. This does not verify file
contents, inspect conversations or check whether an agent finished.

Low space takes notification priority, then recovery, incomplete checks
and handoffs, then profile updates and retention. Read the counts for
concurrent warnings. Only fixed text
goes to the desktop; it can be visible on a lock screen. As for profile
alerts, a local session bus and `/usr/bin/gdbus` are required for delivery.
A partial scan or failed delivery exits nonzero. Neither changes the Bay.

**History busy?** A manual Save that cannot acquire the history lock
reports `[history_busy]` rather than waiting for another reader or writer
while the terminal is paused. Let the conflicting operation finish, check
History, then request another Save if needed. `--save-anyway` only
acknowledges low space; it cannot override a lock.
The same lock rule applies to supervisor captures on Open, reattachment,
handoff, timer and Stop. A refused Stop resumes the workload instead of
ending it without the required checkpoint. A timer failure appears in
status and leaves the next attempt to the normal schedule. This is not
a timeout on disk I/O, and a batch job that has exited cannot resume.

**Notify me when this command returns.** On a host-managed workspace:

```sh
bay checkpoint --notify --label "before refactoring"
bay stop --notify --checkpoint
```

Put `--notify` before `--save-anyway`, `--label` or `--checkpoint`.
These are per-command notifications, not a watcher. After selection,
the host reports completion or asks you to inspect the result. A failed
reply can follow a committed save, so check History before retrying.
Success does not promise a conversation was captured or that Stop made
a new checkpoint. Unlike an explicit alert scan, the operation's exit
status and receipt are preserved even when desktop delivery fails.
No alert is sent on selection failure or for automatic checkpoints.

## Inspect a desktop view

`bay desktop snapshot` reads the Rust registry once. Add `--git` for a local Git check, not a fetch. Pipe the result directly to **one** inspector. These experimental clients are separate from the CLI and the preview kit. Neither is required for `bay -i`.

With `--git`, **Needs attention** includes the same cases as
`bay list --git-review`: local edits, ahead or behind commits, missing
tracking or uncertain results. A plain folder does not raise a Git flag.
Without `--git`, **No flags** says nothing about uncommitted or unpushed
work. Check the Git line before closing a project.

```sh
# From the checkout. Build only the client you want.
cargo +1.100.0 build --locked --manifest-path tools/inspector/Cargo.toml -p bay-inspector-iced
bay desktop snapshot --git | tools/inspector/target/debug/bay-inspector-iced

# Alternative: the same snapshot format, rendered with the system webview.
cargo +1.100.0 build --locked --manifest-path tools/inspector/Cargo.toml -p bay-inspector-tauri
bay desktop snapshot | tools/inspector/target/debug/bay-inspector-tauri

# Keep the pipe open for read-only updates. Either renderer accepts --watch.
bay desktop watch | tools/inspector/target/debug/bay-inspector-tauri --watch
```

Linux tests use X11 and software rendering. Iced needs the X11 and font libraries; Tauri also needs GTK 3 and WebKitGTK 4.1 with development files and `pkg-config` at build time. Neither needs a web server. **Ctrl+F** searches by name or UUID. Use **↑/↓** or click to select; **Esc** clears the filter. **Page Up/Down** scroll through the selected workspace. Read the capture time before acting. Close and run the pipe again to refresh.

**Find work needing attention.** Type `!` in either inspector's search
field to see only flagged workspaces. Add a name or UUID fragment, for
example `! api`. This filters the supplied observations; it never runs
additional checks. If a watch update clears the selected flag, the
command guide closes. Select again even if the flag later returns.
Press **Esc** in search to show all rows.

**Watch** sends a newline-delimited observation, then waits five seconds after each delivery. It does not run Git, managed-file comparisons, route checks, exchange checks or checkpoint inventory on a loop. Use a one-shot snapshot for these. **Limited checks** is not a clean bill of health. The inspector samples the newest complete frame once a second. It follows the selected UUID through reordering; if the workspace disappears, select another row. A registry replacement ends the producer instead of switching owners.

**Selection no longer available** stays visible even if the same UUID returns after an empty update. Press **↓** for the first visible workspace or **↑** for the last. Once selected, the arrows stop at the ends. Changing the search also lets you choose a new match.

**Same name twice?** Both inspectors show the full UUID in the list
for duplicate names, even if a filter hides the other match. In Iced,
Live appears in amber alongside the runtime state. Check the full UUID
and workspace mode before using a host command.

**Stale** means Bay observed a frame at least ten seconds old or with a future capture time. Only a newer, timely observation can clear that warning. Adjusting the system clock cannot make the same frame fresh again. **Disconnected** means end of input, including when the producer failed. **Invalid feed** means an incomplete, oversized, invalid or out-of-order update. The last good frame stays visible. Check the producer's terminal and restart the pipe. Never feed a watch stream into a client without `--watch`: the default expects one closed document.

In the Linux WebKit view, **Enter** moves from search to the selected row. Orca can announce selection changes and empty results; the native notification path needs ATK 2.50 or later. Identical labels include the UUID. The inspector follows GTK 3 `HighContrast` and `HighContrastInverse` changes while open. The filled row stays selected while the double outline follows keyboard focus. These accessibility checks do not extend to the Iced prototype.

In either inspector, **Commands** or **Ctrl+K** opens a searchable host reference for the selected UUID. Try `history retained` or `memory`. **Page Up/Down** scrolls the reference without moving focus out of the filter or scrolling the workspace behind it. **Esc** returns to the library. A watch update that renames or removes the target closes the reference; a reorder keeps the same UUID. These are examples, not buttons to run a command. Check the registry and UUID before using them in a trusted host terminal. `plan` and `config explain` can disclose host paths or arguments. `checkpoint list` is read-only during a host-supervised run. `config explain` requires a stopped workspace. When stopped, either command may finish pending recovery.

For connectivity issues, search **Required services** before starting
a Process workspace, **Active routes** for a running host-managed Bay,
or **Broker audit capacity** for unresolved decisions. The first report
can show private service names. None of these checks contacts a provider.
Search **Terminal occupancy** before opening an extra shell. The guide
only shows the UUID-specific command; it never requests these reports.

- Each row shows the workspace identity, Live or Draft, barrier, phase, settings warnings, available memory and process observations, and up to five recent checkpoint events. **VM custody** is not a guest health check. **Unavailable** is not zero. A checkpoint count is not proof of recoverability. Use `bay status` and `bay terminals` on the host to investigate warnings.
- This is a sequence of observations, not an atomic freeze. Contradictory workspace state can leave one UUID without details. The inspector releases the registry lock during probes and output. If enrollment, retirement or a storage change invalidates the inventory, capture again. Missing workspace storage is not an empty library. No selection authorizes an operation or attaches a terminal.
- Keep snapshots private. They include names, UUIDs and work activity, not paths, command lines, checkpoint notes, conversations, credentials or terminal output. Both clients accept only schema 1 on standard input, up to 512 rows and 2 MiB. A valid file is not proof of origin. Run trusted binaries only: read-only describes the interface, not OS isolation of a desktop program running as you.

See the [Linux comparison](../acceptance.md#desktop-inspectors) for measured limits.

## Private host adapter

`bay adapter` reads framed requests on stdin and writes replies on stdout. **Only a trusted host client** should launch it. Do not give the pipe, registry or host binary to a workload. The v1 batch capability is for a **stopped Process Draft with network off**. It refuses Live, other barriers and other network modes rather than converting them. Use `bay` for interactive sessions. This adapter does not attach to a terminal, run a daemon or authorize a new agent.

Use `bay_execution::Client::connect` with the child's stdout, stdin and required feature names. Call `inspect` with the workspace UUID to obtain the exact owner, generation and policy binding for `run` or `download`. Give each mutation a new operation UUID. A retry with the same binding, operation, task and input returns the receipt **without** replaying the program or storing its output. Different inputs are stale. After a disconnect use `receipt`, not a new operation. `lost` means the effects are uncertain. Review the files before doing more work.

**Require an unchanged last save.** Negotiate `checkpoint_guard_v1` on the
batch pipe. Use `download_at` instead of `download`, or `run_at` instead
of `run` for `upload` and `checkpoint` only. Add `manifest_sha256` to the
action, from the newest `bay checkpoint list` row. Bay compares the exact
digest while holding stopped workspace custody through the action. A
different head returns `stale` without bytes or a new operation. An exact
retry returns the prior receipt even after the head moves. Removing or
changing the pin cannot replay that receipt as a new request. This does
not freeze unsaved files between calls or make a series of calls atomic.

**Also reject unsaved changes.** For small, quiescent Drafts negotiate
`project_guard_v1` and use `download_with_project` or `run_with_project`.
Alongside `manifest_sha256`, supply `entries`: all descendants of the
project root, in byte order, using transfer descriptors with project-relative
paths. Include empty directories but not the root. `[]` requires an empty
project. Bay checks names, kinds, modes, lengths and file SHA-256 under
the same workspace lock, up to 8 MiB of file data. Extra or changed files
refuse the action. The guard does not compare times, root permissions or
the private home. Keep other host writers out during each action. Exact
receipt replay checks the original request, not the resulting files.

Each pipe checks the registry directory identity and owner before dispatching each request. If the directory is missing, replaced (even by a copy with the same owner), or its owner can no longer be confirmed, the pipe stays `stale` even after the original returns. Close it, independently check the binding and reconnect. Stop clients before moving a registry; this check does not make registry replacement during an active request safe.

`inspect`, `download` and `run` do not settle an interrupted Restore or take over a previous supervisor. A busy workspace returns `capacity`. If stopped custody, history or an exchange cannot be verified, `cleanup_pending` returns no data or new execution receipt. Preserve both project versions and review recovery on the host before inspecting again. Use `receipt` to check an earlier request; a blocked inspection says nothing about its outcome.

- `exec` takes literal argv, the configured project working directory, binary stdin, a deadline of 1–300000 ms and a per-stream output limit. It drains additional bytes, marks truncation and reports exit, signal where available, wall time and available cgroup measurements. Normal stop checkpoints still apply. A second pipe can request `cancel` and query the receipt until cleanup completes. `cancel_requested` alone is not proof of shutdown.
- `provision` creates a Trial from a reviewed template. Require `trial_lifecycle` and, for named binaries, `trial_tools`. For example, preview `bay trial create --id PARENT --path input --tool gents -n` and send `parent` (UUID), `point: "latest"`, `paths: ["input"]`, `tools: ["gents"]`, `ttl: 3600`, the preview's `plan_id` as `approval` and a fresh `operation` UUID. Omit `tools` for no binaries. Changing the selection requires a new review and operation. Use `dispose` with the original operation and approval to retire that attempt.
- `checkpoint` records a manual point. `upload` creates a new file or tree, never overwrites an existing destination. `download` returns a manifest and bytes. Select project-relative paths only. A bundle starts with its root at `""`; subsequent entries are relative to it. Concatenate file contents in manifest order. Validate the returned sizes and SHA-256 digests.
- Each frame starts with a kind byte and a big-endian 32-bit payload length. Begin with JSON (kind 1) `{"major":1,"required":["batch"]}` and read a JSON welcome. For each request send JSON then input (2); read JSON then stdout or download bytes (3), then stderr (4). Send even empty frames. JSON is limited to 64 KiB, binary frames to 8 MiB each. Unknown versions, required features and unexpected fields close the pipe. [Rust types](../../crates/bay-execution/src/lib.rs) and [client examples](../../crates/bay-cli/tests/adapter.rs) define the messages.

Send top-level JSON **objects** for Hello, Welcome, Request and Reply.
Field order does not matter. A positional array is not a compatible
envelope, even when its elements have the expected types. This rule
does not change binary stdin, stdout or stderr frames.

**Lost reply or broken pipe?** After transmission begins, the Rust
client retires the pipe on a failed write, flush, truncated or malformed
frame, or mismatched request ID. Further calls fail with `Disconnected`
without sending another command. Reconnect to the verified owner and
look up the original operation receipt before considering a retry.
A complete policy denial is a valid reply. Rejecting an oversized
request locally before sending it also leaves the pipe usable.

### Read-only workspace status

A failed typed observation must return empty output and error streams.
The Rust client treats a failure carrying data as a malformed frame,
not as a new reading or a normal refusal. Neither successful nor failed
observations can carry execution targets, receipts, bundles or replay
flags. This applies to group and transfer reports too, not to batch
commands that legitimately return output and receipts.

Typed workspace, resource, group and transfer observations use a JSON
object at the top level. Match by field name, not by position: object key
order may vary, but a positional array is not a compatible observation.

A trusted host display can launch `bay adapter status UUID` and require `workspace_status_v1`. Use `client.status(&owner, uuid, generation, false)` for a fresh compact observation. To permit local Git checks instead, launch `bay adapter status UUID --git`, require `workspace_status_git_v1` and pass `true`. These are separate permissions, not a runtime switch. Neither pipe accepts terminal, resource, transfer or execution requests.

A `status` request takes `owner`, `workspace`, `generation` and `git`, with empty binary input. The output wraps the [compact JSON](#actions-and-resources) in `status` alongside a host boot-clock `monotonic_ms` sampled before inspection. At two seconds the adapter returns `timed_out` without data; the same pipe can serve another request. The Rust client also rejects delayed or future readings. Refresh only while visible. A stale connection must be closed and the binding reviewed again, including after a rename. Do not infer pane ownership or grant control from a label.

### Broker journal warnings

For an explicitly authorized host display, start `bay adapter audit UUID`,
require `broker_audit_v1` and call `client.audit(&owner, uuid, generation)`.
The `audit` action accepts those three fields and empty input only. This
pipe cannot execute tasks, inspect individual decisions or withdraw grants.

`capacity` is `absent`, `normal`, `low` or `exhausted`, as in
`bay policy audit --capacity`. It is journal headroom, not disk space or
proof that the next request will fit. `absent` does not prove no prior
use. Check current grants for `unknown_approvals` and check the provider
for `unknown_requests` before repeating work. Requests may still be in
flight. The display learns these counts but not route names, completed
usage, exact bytes, correlation IDs or credentials.

Read on demand: this verifies the local journal. Discard snapshots after
two seconds. A `setup_failed` or `timed_out` observation is not an empty
journal; reconnect after `stale`.

### Grant deadline warnings

Launch `bay adapter deadlines UUID`, require `grant_deadlines_v1` and call
`client.deadlines(&owner, uuid, generation)`. Send `deadlines` with those
three fields and empty input. `expired` counts saved deadlines already
reached; `expiring` counts the next hour, including the far endpoint.
This includes optional and withheld grants, even while a Bay runs.
No account lookups, route names, operations, exact deadlines or authority
to make requests. Zero counts don't mean there are no grants. This is
not a live lease, provider or WIP schedule check.

Refresh while visible. Discard readings after two seconds. `setup_failed`
means the saved state could not be verified, not zero. Reconnect after
`stale`. Review exact operations with `bay policy inventory --expires-within 3600`
on the trusted host.

### Saved route requirements

For a display that needs to show **why a cold launch is blocked** without
seeing service names, start `bay adapter requirements UUID`, require
`route_requirements_v1` and call `client.requirements(&owner, uuid, generation)`.
A `requirements` request has these three fields and empty input. The reply
counts only required routes by eligibility, absence, operation mismatch,
expiry and withholding. Zero requirements does not mean online. No grants,
credentials or service identities are returned. Use `bay policy required`
on the trusted host to investigate names.

This is a stopped-workspace snapshot, not a live permission check.
Discard it after two seconds. Retry `capacity` after the lock is released.
`setup_failed` is not an empty list; check stopped state and policy.
Reconnect after `stale`. No requests to change access or start a run are
accepted on this pipe.

**Budget time for a cold job.** Start `bay adapter requirements UUID
--min-remaining 1800` and require `route_requirements_window_v1`.
Call `client.requirements_window(&owner, uuid, generation, 1800)`.
Only `eligible_through` counts grants lasting beyond the interval.
`expiring` counts usable grants ending within it; `expired` counts
already expired grants. The counts are disjoint. Compare
`eligible_through` with `total`, not with the count of saved grants.
The host fixes the interval (0–86400 seconds) at pipe creation. Even
explicit zero needs this separate feature. The same empty-input
`requirements` request cannot select a different duration, reveal
deadlines or check a running listener. This does not reserve access.

**One running Bay.** Start `bay adapter requirements UUID --run RUN_UUID`
with the epoch from `bay policy runtime`. Require `runtime_requirements_v1`
and call `client.runtime_requirements(&owner, uuid, generation, run_epoch)`.
The `runtime_requirements` request carries owner, workspace and generation
with empty input. The pipe is bound to that run, not just the workspace.
It returns only these identities (without owner), `run_epoch`,
`monotonic_ms`, `total` and `unavailable` counts. No route names, operations,
account details or optional lease counts. A missing reading is not zero.
Discard after two seconds. After Stop or restart, select a new run and
reconnect; a stale pipe cannot follow a replacement. No upstream probes.

**Will required services last through a task?** The trusted launcher can
set one fixed threshold, for example:

```sh
bay adapter requirements UUID --run RUN_UUID --min-remaining 300
```

Negotiate `runtime_requirements_window_v1` **instead of** the ordinary
feature. Use the same empty-input `runtime_requirements` request. The
reply includes `minimum_remaining_seconds`; the Rust client checks that
field with `client.runtime_requirements_window(&owner, uuid, generation,
run_epoch, 300)`. The observer cannot select another threshold. The host
accepts 0–86400 seconds; even explicit zero uses the new protocol.
`unavailable` includes required leases expiring at or before the threshold
on either clock, not optional services. This check does not reserve
access: account changes, revocation or time spent since the reading can
still invalidate it. Do not treat zero requirements as proof of access.

### Staged tool health

Start `bay adapter tools UUID`, negotiate `staged_tools_v1` and call
`client.tools(&owner, uuid, generation)` with the pinned identity.
The `tools` action accepts empty input only. It counts staged slots,
not distinct binaries: `verified` matches local shared pins, `missing`
means absent shared objects, `standalone` counts measured private
binaries with no trusted comparison and `unverified` counts the rest.
No slot names, paths or digests. No execution, repair or launch approval.

Zero staged slots says nothing about system tools. Guest images are
unsupported, not empty. Discard samples after two seconds. Retry
`capacity` after contention; on `stale` reselect. A timeout or setup
failure is not a healthy result. Use `bay tool verify --id UUID` on
the trusted host to investigate.

### Git recovery shelf

For one on-demand local verification, launch `bay adapter wip UUID`,
require `git_shelf_v1` and call `client.wip(&owner, uuid, generation)`.
The `wip` action accepts no input bytes. `empty` means no recorded save;
`missing_baseline` means there is other evidence but no latest receipt.
`verified` reports the sequence and bundle size, upload state for that
save, last acknowledged sequence if known, and local schedule state.
An authorized schedule does not prove a timer is installed. A confirmed
upload is historical, not a fresh check of the remote or working tree.

This reads the bundle, so avoid frequent polling. Discard observations
after two seconds. `capacity` means busy, `setup_failed` can mean damage,
and `timed_out` means verification took too long for a fresh reading.
None mean empty. The pipe returns no account, URL, path, ref, commit or
cancellation handle. It cannot save, schedule, upload or cancel.

### Recent checkpoint events

For a trusted host display launch `bay adapter history UUID`, require `checkpoint_history_v1` and call `client.history(&owner, uuid, generation)`. The `history` action carries `owner`, `workspace` and `generation` with empty input. It returns the retained count and up to five newest retained events: sequence, cause, protected and pinned flags, and saved or incomplete conversation coverage. No labels, paths, conversation IDs or contents. Protection can be outside this window. Sequence numbers restart after Reset; replace the display on refresh, never use them as restore IDs.

If a matched Apply appears in this window, the newest one must carry
protection. An older match can remain pinned but cannot still be the
protected point. If there is no match and Beginning is visible, it must
be protected. Reject a conflicting report rather than displaying an
older point as the current recovery baseline.

A sample expires after two seconds on the host boot clock. `capacity` means the history lock was busy; retry later. `setup_failed` means the timeline could not be read safely, including when recovery is pending. Neither means empty history. The reader never repairs history or verifies file payloads. Reconnect after `stale`. No start, file inspection or restore authority travels over this pipe.

### Checkpoint storage for a host display

For a stopped Bay, launch `bay adapter history UUID --storage`, require
`checkpoint_storage_v1` and call `client.history_storage(&owner, uuid,
generation)`. The `history_storage` action takes those fields and empty
input. It reports logical bytes, allocated history blocks in bytes, the
retention charge and budget, the protected and pinned minimum, rolling-only
and Undo-only bytes and pending cleanup. It omits free space, inode counts,
names, checkpoint IDs and conversation coverage. Neither the usual history
pipe nor the retention pipe grants this capability.

Request on demand: scanning retained manifests and object sizes can be
expensive. Discard samples after two seconds. `capacity` means the workspace
or history lock was busy. A pending capture, Restore or unavailable store
can return `setup_failed`. If measured charges exceed the committed budget,
both the adapter and `bay checkpoint usage` refuse to report hypothetical
evictions as current usage. Verify the retained data before changing the
budget. Treat failure or timeout as unknown. Reconnect
after `stale`. The observation does not start, repair or verify the Bay.
Rolling-only bytes are not guaranteed savings.

For a breakdown from **the same inventory**, use `bay adapter history
UUID --savings` instead. Require `checkpoint_savings_v1` and call
`client.history_savings(&owner, uuid, generation)`. The same empty-input
`history_storage` request on this pipe returns `storage` plus four byte
counts. Subtract `deduplication_bytes` and `compression_bytes` from
`storage.logical_bytes`, then add `frame_header_bytes` to get
`encoded_object_bytes`. These are referenced objects, not filesystem
blocks or reclaimable space. If the breakdown is unavailable, expect
`setup_failed`, not zero savings. The original `--storage` schema is unchanged.

### Will the next checkpoint retire a conversation?

Start `bay adapter history UUID --retention` for a trusted host display.
Require `checkpoint_retention_v1` and call
`client.retention(&owner, uuid, generation)` with no input bytes. This
pipe accepts only `retention`, not `history`, and vice versa.

`expiring` counts rolling checkpoints that one more rolling save would
retire by count. `expiring_sessions` counts those containing an encrypted
conversation, not distinct conversations. Neither includes protected or
pinned saves. If `budget_active` is true, a byte limit may retire more,
even when both counts are zero. This is an estimate, not permission to
save or proof that every Stop triggers a save. Use `bay checkpoint -n`
on the host to inspect individual losses. The observer sends no labels,
checkpoint IDs, contents or approval tokens.

Discard the reading after two seconds. Retry `capacity` later; treat
`setup_failed` and `timed_out` as unknown, never zero. Reconnect after
`stale`. Reading this pipe neither repairs interrupted history nor
verifies or decrypts saved data.

### Read-only Trial inventory

Launch `bay adapter trials UUID` for one parent. Require `trial_inventory_v1` and call `client.trials(&owner, uuid, generation)` with the approved parent identity. The `trials` request carries `owner`, `workspace` and `generation`, with empty input. An empty list means no registered children, not that cleanup has finished. A failed inspection is **not** an empty list. Retry `capacity` on the same pipe when the registry writer finishes. Reconnect after a stale binding.

Each child includes its UUID, base point, expiry (Unix milliseconds), expired flag, promotion reference if present, input and tool counts and whether model access was configured. No file names, content, tool names or provider addresses are returned. Expiry is evaluated at `observed_unix_ms`; the host and client reject samples aged two seconds on the boot clock. This is a snapshot, not permission to run a Trial, import results or dispose of it.

**Which children need recovery?** Start a separate
`bay adapter trials UUID --recovery` pipe and require `trial_recovery_v1`.
Use `client.trial_recovery(&owner, uuid, generation)` with the same
empty-input `trials` request. This pipe returns the parent UUID,
generation, boot-clock time and child UUIDs in ascending order with
only their recovery state. It does not return the inventory fields.
`pending` suggests inspecting `bay trial recover CHILD_UUID` on the host.
`unknown` includes a busy writer or unresolved custody; do not assume
the child stopped. `stopped` does not check lease validity or authorize
execution. Nothing is repaired, launched or discarded by the observer.
Discard samples after two seconds. An unreadable registration fails
the sample. An empty result only describes registered children, not
deleted attempts or abandoned staging directories.

### Read-only Resources pipe

For a local status display, launch `bay adapter resources UUID` with the **workspace UUID**, not its name. Require `bay_execution::resources::FEATURE` (`resources_v1`) at connection time. Use the trusted owner from `bay owner`, the UUID and the `generation` from `bay status UUID --json` to call `client.resources(&owner, uuid, generation)`. Send `{"op":"resources","owner":"…","workspace":"…","generation":1}` as the request's `action` with empty input. A `ready` reply carries the same typed JSON sample as `bay resources UUID --json` in its output frame. `ready` means the observation was delivered, **not** that a workload is running.

The pipe accepts no execution, start, transfer or other workspace requests. Replacing the registered directory or changing its configuration retires the connection on observation. Recheck the UUID and generation and reconnect, never follow a changed name. Sample only when visible; use the host boot clock and run epoch, not a wall-clock timestamp. `stopped` and `unavailable` have no run counters. A stalled reader cannot keep a workload alive or force a backlog of measurements.

### Read-only broker traffic pipe

Use `bay adapter traffic UUID` with `broker_traffic_v1` and `client.traffic(&owner, uuid, generation)`. This permission is separate from `resources_v1`. Only the `traffic` request with that owner, workspace UUID, generation and empty input is accepted. There is no permission to send requests, grant a route, start a terminal or execute a task.

`traffic.state` is `observed`, `stopped`, `disabled`, `unsupported` or `unavailable`. Only `observed` carries `run_epoch`, `from_workspace_bytes` and `to_workspace_bytes`. These are cumulative **broker socket** bytes including refusals, not external traffic or billing. Ignore repeated samples with the same `monotonic_ms`; never subtract totals across epochs. Read only while visible. The terminal supervisor shares its one-second sample across clients. A sample aged two seconds is no longer usable. Reconnect after `stale`.

### Read-only terminal occupancy

Launch `bay adapter terminals UUID` separately and require `bay_execution::terminals::FEATURE` (`terminal_occupancy_v1`). Call `client.terminals(&owner, uuid, generation)` using the same trusted inputs. The `terminals` action has no binary input. Neither observation pipe can request the other's data.

A supervisor reading already two seconds old arrives as `unavailable`. If a valid sample ages out while the adapter prepares its response, the host returns `timed_out` without a payload. Retry on the same pipe. `stopped`, `unsupported` and `unavailable` carry only `state`, never a run ID or viewer counts. The Rust client rejects contradictory fields. Rust callers match these as `Occupancy::Stopped {}`, `Occupancy::Unsupported {}` and `Occupancy::Unavailable {}`; the JSON format is unchanged.

`observed` identifies the run epoch, primary terminal (`controlled`, `detached` or `absent`), number of viewers and extra shells, how many extra shells are attached, and whether a control request or supervisor problem needs attention. No shell IDs, leases, error text, terminal contents or process IDs. A missing primary does **not** prove an empty run. `stopped`, `unavailable` and `unsupported` carry no occupancy counts. The client rejects observations two seconds old or older. Refresh before showing a live state. This is not authority to attach, focus, stop or transfer a session.

### Harbor offline fixture

The [Harbor provider](../../tools/harbor/bay_harbor.py) uses `import_path = "bay_harbor:BayEnvironment"` with `tools/harbor` on the trusted Python import path. Use Harbor 0.28.0, an empty environment definition, Linux and explicit `no-network`. Supply trusted host options `bay` (absolute executable), `registry` (private registry), `parent` (UUID), `point`, `paths`, `ttl` and `approval` (the exact Trial creation preview ID). Never accept these options from task content. A fresh instance provisions a separate Trial with the approved inputs. `stop(delete=False)` keeps the files until explicitly discarded, subject to expiry. `delete=True` authorizes disposal of that automated attempt, not the template.

Run `python -I tools/harbor/qualify.py --bay target/debug/bay` from a Python environment with Harbor installed. The adapted arithmetic fixture compares a no-op leaving an incorrect initial answer untouched and a reference solution with native controls. It uses separate verifier Trials and checks missing evidence and deadlines. This does not qualify an unmodified benchmark, arbitrary Docker builds, a model or a privileged installer. Provide commands as Bash text, use `/work/repo`, and transfer to new paths only. Downloads are private, non-executable data. Unsupported users, resource settings, mounts and Internet access are refused.

### Compare signed model requests

Only one lab may claim the same model file at a time. A busy fixture, memory pressure or a low disk reserve aborts the run; resolve contention before starting a new comparison.

Use the [pinned model fixture](../acceptance.md) (`llama/llama-server`, runtime libraries and `cache/qwen-verified.gguf` under `BAY_E2E_FIXTURES`), a trusted Gents rc8 executable and a delegated user scope. The stock Gents print command may try to manage a user service. This lab starts a private node explicitly and submits a signed request to its GraphQL endpoint instead.

```sh
systemd-run --user --quiet --scope -p MemoryMax=5G -p MemorySwapMax=0 \
  -p TasksMax=512 -p CPUQuota=400% python3 -IB scripts/rust-inference.py \
  --bay target/release/bay --gents /absolute/path/to/gents
```

Both runs use new homes, the same model and prompt, minimal tools, no host bash, and separate cold llama.cpp processes. The native control runs Gents without Bay inside a disposable bubblewrap namespace with a private relay to the test server. It is **not** an unrestricted host baseline. Compare `wall_s` (launch, init, request, shutdown), `max_child_rss_kib` (largest child, not total RAM) and `private_kib` (allocated files, excluding shared binaries and model weights). A wrong answer is a model result. Missing terminal output or no token generation is a failed infrastructure check.

With Harbor 0.28.0 installed, append `--harbor` to run the [adapted model case](../../tools/harbor/local_grade.py). The host supplies reviewed `tools` and `model` options. Only `allowlist` with `allowed_hosts = ["127.0.0.1"]` in both policies permits the model, and only through the selected broker route. The agent can't select the provider or use the provider's host network. A fresh `no-network` verifier receives only the answer and ordinary checkpoint input, not the agent's home, tools or model. This uses Harbor's agent and environment factories, not the upstream Gents root installer or an unchanged benchmark suite.

Harbor starts a third cold model process, so neither prior prompt caches nor generation counters carry over. If the host pressure gate interrupts a comparison, report it as incomplete, not a zero grade.

<details>
<summary>What did the local check actually demonstrate?</summary>

One signed arithmetic request asking for `21 × 2` on Linux with Gents rc8 and the pinned Qwen model. Each arm logged two token generations and returned the required terminal answer, `42`.

| Run | Wall | Turn | Largest child RSS | Private allocation |
| --- | ---: | ---: | ---: | ---: |
| Process Trial | 8.283 s | 6.628 s | 549,556 KiB | 792 KiB |
| Native control | 8.805 s | 6.725 s | 587,968 KiB | 740 KiB |

The Harbor agent ran separately against a third cold server (two generations, 6.588 s turn). Its isolated verifier returned `1`; the no-op and reference controls returned `0` and `1`. These observations are not throughput, general coding quality or a performance guarantee. They exclude enrollment, model loading and the shared executable. A cold model process does not clear the host filesystem cache.

</details>

### Qualify the Gents evaluation node

This is a [separate provider patch](../../tools/gents/rc8.patch), **not** a flag in the published Gents binary. Use the [rc8 source archive](https://github.com/gents-ai/gents/archive/refs/tags/v1.0.0-rc8.tar.gz) and the matching Linux x86-64 release binary. Both are checked by digest. Supply a **new** checkout directory. The smoke test uses Cargo offline for the controller; cache its dependencies first.

```sh
python3 -IB tools/gents/prepare.py "$archive" .build/gents-private
systemd-run --user --quiet --scope -p MemoryMax=5G -p MemorySwapMax=0 \
  -p TasksMax=512 -p CPUQuota=300% python3 -IB tools/gents/qualify.py \
  --checkout .build/gents-private/gents-1.0.0-rc8 \
  --bay target/release/bay --gents "$gents" --model
```

Without `--model`, the lifecycle drill stays offline. The [qualification driver](../../tools/gents/qualify.py) compiles the actual rc8 `NodeControl` interface with Bay's implementation. It uses a new synthetic node store, signed GraphQL requests, abrupt termination, same-identity restart, graceful stop and controller loss. The optional turn uses the same local Qwen fixture as above. This checks the controller with a real node, **not** Gents's full suite runner, scoring or optimizer.

For the [linked host runner](../../tools/gents/README.md#exercise-gents-own-grader), add `--runner /path/to/patched/gents` with `--model`. This separate check uses Gents' own suite execution and scoring. The read-only rc8 canary passed one synthetic arithmetic case. No change to an installed Gents CLI is required.

Restrict use to a trusted single-user lab. The helper exposes an ephemeral host loopback listener for the evaluator, not a remote service. It must be able to rename the two dedicated private directories into the Trial on the **same filesystem**. Keep the signing client separate. A missing cleanup receipt or unsafe output can leave data inside the private Trial. Stop work, inspect the reported Trial and both directory locations, and recover the store and project before confirming discard. Never point this at a personal home or an existing Gents account.

## Keep an encrypted input outside the workspace

Stop the Bay. Choose an independent, trusted native `age` executable, its verified SHA-256 and a recipient you control. Use a public X25519 or hybrid recipient, not an identity, plugin or SSH key. Capture a **new** private input, never a secret already exposed to a project. Choose a lowercase slot, not a sensitive filename.

```sh
bay sealed capture schema --id api --from /private/input --recipient "$public" --age /usr/bin/age --age-sha256 "$pin" -n
bay sealed capture schema --id api --from /private/input --recipient "$public" --age /usr/bin/age --age-sha256 "$pin" --confirm PLAN
bay sealed list --id api
```

Preview checks metadata without reading the input. The path and public recipient appear in the operator's command line, not the receipt. Use one operator-owned regular file (0400 or 0600, at most 1 MiB), no links, outside Bay storage, registered sources, bindings, tracked profile inputs and runtime trees. Linux must grant a read lease and Bay must be able to rule out alternate mounts. Concurrent writers, changed approvals and helper mismatches abort capture.

If a terminal or pipeline stalls, `bay sealed audit` can show the result
even before the original command finishes printing. A delayed reply
describes that operation, not necessarily the current state. Check
`bay sealed list` before acting again. Losing output does not roll back
an export or refund a validation attempt.

Every capture creates a separate revision in `$BAY_HOME/sealed/UUID`. No reader or guest grant is created. Neither a checkpoint nor a workspace or group backup includes these records. `bay manifest`, migration previews and group backup reviews show how many revisions are `local_only`, `withdrawn` or `eligible_for_separate_export`. The last category still needs separate approval. Withdrawal changes `policy_sha256` and invalidates the review even though the encrypted bytes and `inventory_sha256` stay the same. Group inventory uses opaque dependency IDs. Trash and purge retain the separate records; export what you need **before** retiring the workspace. Keep recovery identities separately.

**Remember which inputs went with a checkpoint.** Stop the Bay and select
up to 32 distinct revision IDs from `bay sealed list`. Repeat `--sealed`
for each. These are historical references, not file attachments.

```sh
bay checkpoint create --id api --scope workspace --sealed REVISION -n
bay checkpoint create --id api --scope workspace --sealed REVISION --confirm PLAN
bay sealed status --id api --point POINT
```

In **History** press **i** or search `:save with sealed references`.
Choose Workspace or Paired, then press **s** in the local input list.
Enter row numbers like `1,3`. They refer to the displayed list, not
a later sort. Review the full revision IDs and ciphertext digests
before **Y**. Escape cancels; an unavailable selection never falls
back to saving without references. The ordinary **c** and **C** flows
do not inspect or include sealed inputs.

Compare `capture.sealed` with your records. Only revision IDs and
ciphertext digests travel in history, not slot names, keys, permissions
or ciphertext. Paired capture also accepts references. Host-only capture
does not. `--files-only` excludes conversations, not explicitly requested
references. Automatic checkpoints do not inherit selections. The first
save with references upgrades the history index to version 7. Older
controllers cannot open that history, even after Reset.

To record a selection on a **new Beginning**, preview
`bay checkpoint reset --sealed REVISION -n` and repeat the same selection
with `--confirm REVIEW_ID`. Reset refuses while any point is pinned.
After you unpin, Reset retires **all** prior points. Omit `--sealed` and
the new Beginning records no inputs. A Beginning with references requires
index version 8, which later resets preserve.
Either Create or Reset can combine these references with
`--include-session --key FILE --quiesced`. That key protects the
conversation, not the inputs. A selection cannot restore an export grant.

Use `bay checkpoint list --sealed REVISION` to find points that name
one exact input. Omit the revision for all such points, or type
`history sealed` in the plain console. These filters read only history.

History details show the IDs. In **h** History, select a checkpoint and
press **K** for each revision's local status (`present`, `missing` or
`mismatch`). This reads the local encrypted inventory only on request.
From the main dashboard **K** instead checks the whole Bay's custody
audit. Status checks local ciphertext, not the
ability to decrypt or export. A missing revision does not block file
recovery. Corrupt local records fail inspection; investigate with
`bay sealed audit --inventory`. Restore never grants access, and withdrawal
does not erase history. Back up eligible revisions separately.

In `bay manifest`, migration previews (`transition.state.sealed`) and group backup
member reviews, check `sealed.checkpoint_inputs`. Two points naming the
same revision count once. `present` means matching local ciphertext,
not a working recovery key. `missing` identifies dependencies with no
local record, for example after transfer. A missing **audited local**
record or a conflicting digest blocks the review instead. Withdrawal
reduces `eligible_for_separate_export`, not `present`. No ciphertext is
included in these backups.

**Prove you still have the right key.** Stop the workspace. Use one native, unencrypted `age-keygen` identity (at most 16 KiB, same location and permission rules as capture) and a trusted, independently pinned `age` executable. No plugins, SSH keys or key bundles.

```sh
bay sealed verify REVISION --id api --identity /private/recovery.key --age /usr/bin/age --age-sha256 "$pin" -n
bay sealed verify REVISION --id api --identity /private/recovery.key --age /usr/bin/age --age-sha256 "$pin" --confirm PLAN
```

Preview checks identity metadata, not key bytes. Compare the recipient and ciphertext digests with your trusted records. Confirmation consumes one attempt, even on a wrong key. Bay authenticates the complete local envelope and checks the workspace, revision, slot, portability, length and padding. Success returns just the revision and `verified: true`. No plaintext file, reader permission or export is created. The trusted host and helper process plaintext in memory; this is not protection from the host, memory inspection or swap. Verification also works on local-only and export-withdrawn revisions. It says nothing about an external backup. If verification fails after access begins, `sealed audit` shows an incomplete attempt (`unknown`); inspect privately, then use a new preview.

**Use a private rule without giving it to the project.** A host operator can validate one flat JSON record against a local sealed `record-v1` rule. This is not general JSON Schema. For example, capture the following private file as above:

```json
{"type":"object","properties":{"title":{"type":"string"},"count":{"type":"integer"}},"required":["title"],"additionalProperties":false}
```

Review the exact input yourself before approving. In a trusted host terminal, redirect the same record twice:

```sh
bay sealed validate REVISION --id api --identity /private/recovery.key --age /usr/bin/age --age-sha256 "$pin" -n < record.json
bay sealed validate REVISION --id api --identity /private/recovery.key --age /usr/bin/age --age-sha256 "$pin" --confirm PLAN < record.json
```

**With a Settings key**, use a standalone private record file rather
than redirecting stdin. The same option works without a signing key.
Use an absolute path outside Bay and registered projects, no links,
mode `0400` or `0600`. The file must be distinct from the identity.
Bay reads the record during preview and binds the exact path and bytes
to the review without printing either. A different record needs a new
preview. A refused signature spends no validation attempt.

```sh
bay sealed validate REVISION --id api --record /private/record.json --identity /private/recovery.key --age /usr/bin/age --age-sha256 "$pin" -n
bay sealed validate REVISION --id api --record /private/record.json --identity /private/recovery.key --age /usr/bin/age --age-sha256 "$pin" --confirm PLAN
```

A successful operation prints only `true` or `false`; an error is **not** a negative verdict. Each confirmation covers the exact bytes, even whitespace. Rules and records are each limited to 64 KiB and 128 distinct nonempty field names (128 UTF-8 bytes each). Use exactly the object form shown, with optional `required` naming distinct declared properties. Each property has only `type`: `string`, `integer` (signed 64-bit JSON integer), `boolean` or `null`. Nested records, arrays, floating-point literals, duplicate keys, references, plugins and unknown rule keywords are unsupported. Extra record fields produce `false`.

This is a stopped, host-only operation. No guest route, network request, persistent grant, or use of inert kit records. Even one answer can reveal private information. Bay permits at most **eight** validation attempts per local revision, counting incomplete attempts after durable intent. Rejection before intent does not spend a use. The count lives in the host audit history; it cannot survive rollback of that history. A recovery proof is separate and cannot authorize validation.

**Before spending an attempt**, check `review.validation_budget` in the validation preview. `remaining` includes the attempt being reviewed. Use `bay sealed audit --budget REVISION --id api` to check the same counts without a record or key, even after exhaustion. `unknown` attempts count against the limit; denied requests do not. `bay sealed audit --unknown --id api` lists incomplete decisions for all sealed operations. Neither command retries anything.

You can run `sealed list`, `sealed status --point ID` and `sealed audit`
while the Bay is running. These inspect local host records, not a live
guest filesystem. A busy registry writer can prevent inspection. The
**Sealed inputs** view in `bay -i` and `sealed audit --inventory` count
unknown attempts across all operations (`unknown_attempts`), including
unfinished captures. One revision can have several attempts. A retained
file does not prove an interrupted export or validation succeeded.

For an independently recoverable copy, add `--portable` to **both** capture commands. Then approve the exact revision and a new file in a private folder outside Bay and its projects:

```sh
bay sealed export REVISION --id api --out "$disk/input.age" -n
bay sealed export REVISION --id api --out "$disk/input.age" --confirm PLAN
```

Only the ciphertext is copied. No private key or host binding travels. Holders of the recipient identity can decrypt it without Bay; this access cannot be revoked remotely. Save a trusted copy of the expected ciphertext digest separately. Listing verifies local hashes, not publisher identity or decryption. For independent recovery authenticate the entire age stream first. Check the first JSON line (`version: 1`, `workspace`, `slot`, `revision`, `portable`, `length`) against the expected record. Take exactly `length` binary bytes after the newline and check zero padding to a total of 1 MiB + 256 bytes. Never feed partially verified output to a tool.

**Check a standalone export after losing the source registry.** On a
different stopped Bay, use the original UUID, revision, slot and ciphertext
digest saved independently at capture or export. Keep the private,
operator-owned `0400` or `0600` copy outside Bay and project trees.
Use an independently trusted age binary and a separately held native
identity. Preview checks the ciphertext, not the identity contents.

```sh
bay sealed verify "$revision" --id recovery --export-file "$disk/input.age" \
  --export-source "$source_uuid" --slot schema --ciphertext-sha256 "$pin" \
  --identity "$private_identity" --age "$age" --age-sha256 "$age_pin" -n
# Repeat with --confirm PLAN instead of -n after checking the review.
```

Confirmation uses the destination's Settings approval and audit, checks
the complete stream, portable flag, binding and padding, and reports only
the revision and verification result. A standalone copy has no trusted
recipient fingerprint (`null`). This does not install it, enable validation,
release plaintext or check later withdrawals at the original registry.

To stop **future Bay exports here**, withdraw a portable revision. Use its revision UUID, not a slot name. Review the effect before confirming:

```sh
bay sealed withdraw REVISION --id api -n
bay sealed withdraw REVISION --id api --confirm PLAN
bay sealed list --id api
```

`portable` records the original choice. `export_withdrawn_unix` means export is now blocked, including previously previewed exports. Repeating the same confirmation after a lost reply returns the recorded withdrawal if the approved configuration still matches. The ciphertext stays in the local inventory. No undo: capture a new revision for future exports. This is local policy, not cryptographic erasure. It cannot recall an earlier export, invalidate a recipient key or prevent an operator from restoring a pre-withdrawal registry. Older controllers may refuse to inspect withdrawn revisions.

**Interrupted withdrawal.** Once Bay records a withdrawal intent, both direct and kit exports stop, even if the directory change has not landed. `sealed list` shows `withdrawal_pending: true` in this case, and backup reviews exclude the revision from export eligibility. Finish the withdrawal with the original confirmation or request a new review if settings changed. This does not clear an earlier `unknown` audit record. A denied request alone does not withdraw anything.

**Check disclosure history.** `bay sealed audit --id api` reads local decisions, separately from `sealed list` (retained revisions). Preview does not create an event. Bay records a durable intent before reading an approved input or staging an export. `completed` means the local operation finished, `denied` records a stale confirmation, and `unknown` means Bay has no completion record. Inspect the inventory and destination before requesting a fresh preview. Export approval is single-use once an attempt begins, even if someone later removes the output. A failed prerequisite or malformed command may be refused before the decision stage.

**What if the reply is lost?** A failed receipt write does not undo a
capture, key change or disclosure. Inspect `bay sealed list` and
`bay sealed audit --inventory` and check the destination before retrying.
A completed validation with no visible answer still consumed an attempt.
For a newly completed capture, export, withdrawal, verification or
validation whose output fails, stderr gives an exact host lookup:
`bay sealed audit --correlation UUID --id WORKSPACE_UUID`. Run it to
read that one decision, not the most recent attempt. It does not repeat
the action, recover the validation answer, open a key or certify the
rest of the journal. A repeated, already-recorded withdrawal creates
no new attempt. Missing or unreadable evidence does not prove failure.
A published kit can exist with an incomplete disclosure audit; use
`bay kit verify` with the saved inventory digest. Keep both generations
of checkpoint keys after a rotation even if the command failed to print
its receipt.

**Check custody from the library.** Press **K** in `bay -i`, search **Sealed inputs**, or type `sealed` in plain mode. This checks the selected Bay's local ciphertext and capture log on demand. It shows counts, not revision IDs, slot names, paths or data. A pending withdrawal blocks export of that revision. An unknown capture is neither success nor failure, even when its ciphertext is present. This does not decrypt inputs, test your identity or check backup coverage.

**Is a captured input missing?** `bay sealed audit --inventory --id api` compares the local capture log with verified ciphertext receipts without opening an identity. If `completed_missing` lists a revision, `sealed list` and portable coverage reviews refuse to report a complete inventory. Preserve the registry and recover the original sealed directory with its receipt from a trusted host backup. An exported `.age` file alone is not that directory. `unknown_retained` and `unknown_absent` distinguish interrupted captures without changing the original decision. `unattributed` means no corresponding capture decision was found, for example on an older registry. `pending_withdrawals` lists blocked revisions awaiting withdrawal. The check cannot detect loss of both the receipt and audit trail, or prove that a key can decrypt the data.

The private `$BAY_HOME/sealed-audit/UUID` records identify operator UID, workspace, generation, policy digest, time, operation, revision and correlation ID. They exclude filenames, keys, approval tokens and content. They stay on the host; they are not an external tamper-proof log. An administrator rolling back or deleting registry state can also roll back this protection.

## Inspect a workspace group

A group names a selection, not a shared filesystem. Stop the proposed members before confirming membership. `update` replaces the **whole** selection. Names resolve to UUIDs, so renaming a member does not change the selection. Restoring a quarantined member makes that same ID visible again. Adding a new Bay with its old name does not.

```sh
bay group create backend api database -n
bay group create backend api database --confirm PLAN
bay group list
bay group show backend
bay group memberships "$workspace_uuid"
bay group check backend
bay group check backend --min-remaining 1800
bay group git backend
bay group writers backend
bay group observations backend --max-age-ms 60000
bay group exports backend --max-age-seconds 86400
bay group update backend database worker -n
bay group update backend database worker --confirm NEW_PLAN
```

Group reports are snapshots. Bay releases member and registry locks
before writing the reply, so a slow pipe does not block a new selection.
If Create, Update or Remove says **selection committed** but the reply
was lost, check `bay group list` for the reported UUID and revision
before doing anything else. A removed name can be reused by another
group. Never replay a lost Create on the strength of a name alone.

To forget just the selection, use `bay group remove backend -n` and then `bay group remove backend --confirm PLAN`. Review the group UUID, revision and member IDs. Removal works even if a member is quarantined or missing. It does not stop sessions, purge files or revoke grants. It also does not erase encrypted backups, but `group receipt` can no longer verify that original selection. Recreating the name gives it a new ID.

Review `previous`, `proposed` and `plan_id` before confirming. `show` reports a membership revision, unavailable UUIDs, approved barriers and dependency IDs without exposing raw host paths. A declared dependency is not proof that its bytes are available. External writers and mount aliases are unknown; group Move is unsupported.

**Which groups depend on this Bay?** Press **G** in the library, search `:groups` or type `groups` in plain mode. `bay group memberships UUID` lists only matching group names, IDs and revisions, even if the workspace has since been quarantined or purged. An empty array means no selection references that ID. It says nothing about workspace existence or backup health.

Use `bay group check backend` after recovery or before a backup. It reads each stopped Draft separately, without starting a provider or repairing files. **Read the JSON `ok` field**; command success means the report was produced, not that every member passed. A blocked member reports a reason without hiding the other results. `verified_points` and `verified_ancestry` count checked saves; null means verification failed. `image_verified` is null for Process and false for a missing or mismatched image. Check again after installing images. Current tree readability is not equality with a checkpoint. This is not a consistent group snapshot, an application health check or permission to start a writer.

If the selected directory no longer matches its lock at the end of
a member scan, both `group check` and `group exports` report that
member as `unavailable` instead of attributing results to a replacement.
Other members still get their own results.

For a configured microVM entry, group readiness checks the returned
terminal's selected journal before reporting image availability. A missing
expected history, ambiguous match, unsupported cold header or unfinished
last record blocks resume as `conversation_unavailable`, without printing
the session ID. A guest stopped before its first turn may have no history.
Switching harnesses checks the old record for retirement, not for future
appends. This does not start a VM or predict a successful conversation.

`stop_or_recover` includes a controller, broker, batch or metrics socket
left behind after interruption, even if no scope is visible. Group
readiness and export reports mark that member blocked. A whole-group
backup or comparison refuses the entire selection. These operations
never connect to or remove a leftover socket. Check the affected Bay's
status and finish recovery before retrying.

**What needs committing or pushing in this group?** `bay group git backend`
checks only selected Bays, one local checkout at a time. The top-level
`needs_review` counts flagged members. Check each member's `git.dirty`,
`git.ahead`, `git.behind` and `git.tracking`. A clean tracked branch
even with its local upstream and an observed non-repository need no
review. Missing upstream, unavailable members and guest custody do.
No fetch, branch names, filenames, URLs or catalog writes. Local refs
can be stale. The group revision is checked again after probing; member
observations are not simultaneous. Use `group observations` instead for
previously recorded evidence.

For an exact selection, **G** in `bay -i` or `groups` in plain mode
prints `bay group git UUID --revision N` and
`bay group tools UUID --revision N` for each membership. The view
itself does not probe other members. Copy the command to check the
reviewed selection. With `--revision`, Bay requires the UUID, not a
reusable group name, and refuses a stale revision before probing.

Use the same UUID and revision across `show`, `check`, `writers`,
`exports`, `observations`, `backup` and `compare`. For example:

```sh
bay group show "$group" --revision 3
bay group writers "$group" --revision 3
bay group check "$group" --revision 3
bay group backup "$group" --revision 3 --key "$key" --out "$kit" -n
bay group backup "$group" --revision 3 --key "$key" --out "$kit" --confirm "$plan"
bay group compare "$group" --revision 3 --key "$key" --sha256 "$digest" "$kit"
```

If membership changed, review the new selection before continuing.
The pin binds **who is included**, not their current files, host
permissions or readiness. It is not an approval or a lock between
commands. Backup still requires a matching plan; Compare still checks
the archive digest and current Drafts.

**Who else can write through overlapping folders?** Run
`bay group writers UUID --revision N --closure`. Suppose two selected
Drafts can Apply into `src/`. An outside Bay can write the parent
repository, and another can write `tests/` in that repository. The
parent counts once in `direct_outside`, not once per Draft. The sibling
counts once in `indirect_outside` because it overlaps the parent. Neither
outside name, path nor UUID appears. Drafts without exchange don't count
as host writers. `unobserved_roots` counts reached writers whose root
couldn't be confirmed against enrollment. Missing roots still participate
by configured path. Zero outside writers means **unknown**, not exclusive
access: external programs, mount aliases and actual activity are unproven.
Both writer reports require a settled registry, including Bays outside
the selection. An interrupted settings change or migration could change
which folders overlap. Finish recovery first. If membership or an
approved lock changes during inspection, retry rather than relying on
a partial count. These checks do not pause active writers.
No membership changes, locks on outside writers or permission to move.

**Which members still use older registry defaults?** Run
`bay group defaults backend` or `bay group defaults UUID --revision N`.
Each stopped member reports `current` (including both absent), `changed`,
`unrecorded` (no saved revision for today's file), `removed` or `unavailable`.
`needs_review` counts all but `current`. Even a comment changes the revision.
This does not read pending workspace preferences, compare effective settings
or approve anything. A busy or damaged member preserves the other results
but makes the command exit nonzero. Unreadable defaults or a different
revision at the end invalidate the report. No profile contents or digests
are shown. Use `bay list --defaults-review` for registry-wide triage.

**Which Bays need profile review?** Run `bay group profiles backend`
or `bay group profiles UUID --revision N`. Each stopped member reports
counts of fixed pins and current, changed or unavailable followed heads.
`needs_review` counts members with changes or incomplete checks. A change
alone is a successful inspection. Missing or busy members have null
counts; unreadable heads count as unavailable. Incomplete reports retain
the other results and exit nonzero. Changed membership invalidates the
report. Each channel is sampled once per invocation, not simultaneously
with all other channels. No profile names, digests, source paths or file
contents are reported. No adoption or journal write. Use
`bay profile status --updates --id UUID` for the private breakdown.

**Have the installed copies changed?** Use `bay group managed backend`
or `bay group managed UUID --revision N`. This checks only the selected
Bays against their installed profiles, not host sources or newer channel
revisions. `conflicts` counts missing or changed managed files, not seeds.
`unavailable` counts destinations Bay could not check. Both counts are
null for an inaccessible Bay. `needs_review` counts members with either
problem. Known differences alone succeed; an incomplete check prints
the other results and exits nonzero. No paths, file contents or repairs.
Inspect a flagged Bay privately with `bay profile status --files --id UUID`.

**Are this group’s staged tools intact?** Run `bay group tools backend`
or `bay group tools UUID --revision N` for the exact membership. Bay
inspects stopped members individually. Bay reopens shared executables for
each reference, reusing a hash only for an unchanged file identity in the
same pass. If observations disagree about availability or verification,
every reference to that digest reports `unverified` and the totals exclude
its bytes. A `standalone` hash is a measurement, not a trusted pin. An empty
`staged` map covers no system tools. Busy or missing members report
`unavailable`; `guest_image` means tools in the guest were not checked.
Incomplete checks print the other results and exit nonzero. A changed
selection invalidates the report. No tools run, no repairs, and no
simultaneous snapshot. Use registry-wide verification before cleanup.

For recovery planning, `shared.objects` groups observed shared slots by
digest. `references` counts slots, not distinct Bays. `unique_verified_bytes`
counts each verified executable once; `logical_verified_bytes` counts it
once per reference. A missing or unverified object has `verified_bytes:
null` and its slots add to `unresolved_references`. Unreadable members,
invalid descriptors, standalone binaries and guest images are outside
these totals. Check `complete` and each member; zero unresolved shared
references is not a complete backup or a destination space estimate.

**Which Drafts need another export?** `group exports` compares each stopped
Draft's latest local `export --verify` receipt with its current generation
and checkpoint index. `recent_matching` counts only rows where all three
checks pass: age at most the requested seconds, same generation and same
index. A rename can change generation without changing history; a new save
can change history without changing generation. A legacy receipt with no
index reports `null`. Missing receipts are `not_recorded`; unreadable,
invalid or future-dated ones are `unavailable`, here and in `resources`.
Busy, Live, missing or unsettled workspaces have a `blocked` reason instead.

A match **does not mean the archive exists**. Bay does not compare working
files, inspect group backups or test recovery keys here. A receipt can
predate a change of barrier or mode. Keep independent backups and verify
the actual archive before relying on it. This report never starts or
repairs a member.

`stop_or_recover` includes an unfinished capture or Restore, conflicting
Live ownership and incomplete or unreadable Apply/Absorb state. Inspect
the member with `bay status --id UUID` and review any pending exchange
receipt before retrying. Neither group check nor group backup repairs
these conditions. A busy history can also leave `verified_points` null;
retry when its writer finishes.

**Which saved grants need attention?** `bay group deadlines backend --expires-within 900`
reports counts per member without opening credentials or contacting a
provider. Use a group UUID and `--revision N` to pin the selection.
Add `--operation model.chat`, `git.fetch`, `git.push` or `package.download`
to count just one type of grant. The filtered report echoes the operation
you requested, never a route or account name. An unreadable policy is
still unavailable, not zero matching grants.
Choose 0–86400 seconds. `expired` includes the `as_of` Unix second;
`expiring` covers later deadlines up to and including `through`. Both
include optional and withheld grants. A missing or damaged member has
null counts; the command preserves other results and exits nonzero.
`needs_review` counts affected members, not grants. Zero is not proof
of service availability: this checks saved wall-clock deadlines only,
not boot validity, required routes, active leases or Git WIP schedules.

**Will required services last long enough?** Add `--min-remaining 1800`
to `bay group check GROUP_UUID --revision 3` for a 30-minute check.
An explicit 0–86400 seconds selects `bay.group.check-window.v1` and
echoes `minimum_remaining_seconds`. A required grant ending at or before
that horizon counts as `required_route_unavailable`. Optional grants do
not count. Check `ok`, not just the exit code. Inspect a blocked member
privately with `bay policy required --min-remaining 1800 --id UUID`.
Each member is sampled separately. Bay checks the earliest observed
required expiry again against the clock after the last member scan.
A slow scan can therefore turn a previously eligible member into a
blocker. This also applies to the ordinary check with a zero-second
window. It does not re-read every policy, reserve service time, contact
providers or report grant names and deadlines to the group.

**Will every member have a model route?** Run
`bay group check GROUP_UUID --revision 3 --require-model --min-remaining 1800`.
The `bay.group.check-model.v1` report requires **all** named requirements
and **at least one** eligible saved model route per member. Omit the
duration for a zero-second window. The longest eligible model lease can
cover this extra requirement but cannot replace a missing or shorter
named grant. Offline and VM members cannot pass this check. Route
failures share `required_route_unavailable`; use `bay policy required
--check --require-model --min-remaining 1800 --id UUID` privately to
investigate. No credential contents or provider reachability are tested.

`tool_unavailable` means Bay could not resolve a staged tool or the configured managed entry. Check the host installation against an independently saved [tool recipe](#rebuild-a-toolchain). The check uses the launcher's file and pin validation without running executables. It does not test shared libraries, arbitrary commands or shell startup. VM entries use their guest image, not dormant host tools.

For a custom command, an explicit `/opt/bay/bin/pi`, `omp` or `gents`
path requires the corresponding staged tool, even with repeated `/`
or `./` in the directory. These are files: a trailing slash or a child
path blocks readiness. Arguments are not commands; passing a staged path
as an argument does not by itself require the tool.

`cwd_unavailable` means the launcher cannot verify the working directory
under the private project. A stopped microVM with a configured entry
also checks the directory saved for that exact entry. A malformed terminal
record can block this check. The default microVM root shell and full VM
do not depend on it. Inspect `bay status --id UUID` and check for a moved
directory, symlink or mount change. Restore the directory or review a
different `entry.cwd` before reopening. `group exports` can still inspect
backup receipts without a usable launch directory.

`conversation_unavailable` means Bay could not verify native launch metadata, including a pending OMP or Pi switch that must be saved before opening a different entry. Inspect `bay entry status --id ID` before selecting another conversation or recovering a checkpoint. A new entry needs no prior selection, but its discovery and marker directories must be usable if present. The group report omits conversation IDs, paths and text. It never starts a harness, selects a replacement, repairs a torn record or authenticates encrypted checkpoint contents.

Even a switch to a shell needs write access to the workspace's entry
records while a native selection is pending. For a configured command,
`command_unavailable` means Bay cannot prepare its entry records or
the previous claim prevents a cold launch. Inspect `bay entry status
--id ID` and the effects of the last attempt. Group Check does not run
the command, clear a claim or authorize a retry.

`writers` checks registered Live and exchange-enabled original folders.
In addition to identical or nested paths, Bay compares directory identities
with other roots and their visible parents. For example, if one registered
root also appears as a parent of another under a different mount path,
Bay counts the overlap. Sharing only a parent does not make two siblings
overlap. Live enrollment and shared Draft warnings use the same check.
An overlapping Bay outside a group contributes a count to the group
report, not its name or path. A private Draft without exchange is not
a writer of its seed directory. A mount that hides the shared ancestor
may prevent detection.

`root_observed` means the folder matched its recorded identity during inspection. Moving the original aside and creating another folder at the same path does not count. Missing or unverifiable bindings make `roots_complete` false even for writers outside the selection. Bay still reports possible path overlaps. This check takes no writer lock and cannot rule out changes, aliases or external programs. A zero outside count is **not** clearance to move; the report never stops a writer or expands the group.

Host clients can require `group_inventory_v1` during `bay adapter` negotiation and call `Client::group_inventory` with a trusted registry owner, group UUID and exact membership revision. A stale selection returns no graph. The response is a read-only observation like `group show`, never permission to open a terminal, grant access or copy data.

**Give a host display only group reports.** Launch
`bay adapter group "$uuid" --revision "$revision"` and require
`group_reader_v1`. Unlike the general adapter, this pipe accepts only
inventory, readiness, export reminders and writer overlap for that exact
selection. It can reveal member names and declared dependencies. Do not
pass it into a workload. A different request is denied, a busy registry
returns `capacity`, and a changed selection makes the reader `stale`
even if the original list later returns. Recheck the selection before
reconnecting. This binds membership, not each member's current settings.
A failed report (`setup_failed`) does not retire the reader. For example,
an unreadable outside workspace can block overlap review without blocking
the selected group's inventory. Never treat a failed report as zero writers.

For **inventory and staged tool counts only**, start
`bay adapter group UUID --revision N --tools`. Require `group_reader_v1`
and `group_tools_v1`. Pass `Client::group_inventory`'s result to
`Client::group_tools` with the same owner. Inventory includes names and
dependency references. The separate tool reply contains no tool names,
paths or digests. Each stopped host member reports verified shared,
missing shared, verified standalone and unverified slot counts. Zero slots
is different from `unavailable` (including busy or held) and `guest_image`
(not inspected). Samples are sequential, not a launch guarantee. The client
rejects mismatched observed generations and counts aged two seconds or
more from scan start. For slow or incomplete scans, use `bay group tools`
privately on the host. Neither reader starts or repairs a tool.

For **only inventory and transitive writer counts**, start
`bay adapter group UUID --revision N --closure`. Require both
`group_reader_v1` and `group_writer_closure_v1`. Call
`Client::group_inventory`, then `Client::group_writer_closure` with
that inventory and the trusted owner. The reply lists the selected IDs
in `members` and the selected potential writers in `writer_ids`. It
never names writers outside the selection. The client rejects changed
membership or writer IDs, impossible counts or a claim of exclusivity.
Neither the ordinary group reader nor the general pipe offers this action.

The Rust client rejects an incomplete v1 inventory rather than inferring
safe defaults. A registered Live member must declare a writable original;
a Draft must identify its private project. `missing` is valid evidence
of an absent directory, not a successful readiness check. An unavailable
member still occupies its place in the selection. Keep the full list of
unknowns visible when reviewing a potential move.

For the deeper check negotiate `group_check_v1` as well. Pass the trusted owner and that inventory to `Client::group_check`. The client compares the exact ordered IDs, approved generations and barriers of inspected members. A changed generation requires refreshing the inventory. A blocked member can still be reported without opening it. A report with missing members, inconsistent totals, a claimed runtime probe or a writer transfer is rejected.

For a long task, require `group_check_window_v1` and call
`Client::group_check_window(&owner, &inventory, 1800)`. The general
adapter accepts caller-selected windows. To give a display a fixed check,
launch `bay adapter group UUID --revision N --min-remaining 1800` and
require both `group_reader_v1` and `group_check_window_v1`. This reader
allows inventory and the host-selected interval only. Neither the ordinary
group reader nor the writer-closure reader allows window requests.
The result must echo the exact requested window (0–86400 seconds)
and pass the same inventory checks. Inspect `ok` and member blockers.
An unsupported feature is not permission to fall back to a shorter check.
No route names, individual deadlines or credentials are returned.

To include a model requirement, launch `bay adapter group UUID
--revision N --require-model --min-remaining 1800`. Require
`group_reader_v1` and `group_check_model_v1`, fetch the inventory and
call `Client::group_check_model(&owner, &inventory, 1800)`. This is
a separate host-selected reader, not a general adapter feature.
The client rejects an ordinary window report even at the same duration.
Only Process Drafts can pass: Container, gVisor and both VM providers
require offline networking. They must return a blocker, not a checked row.
The dedicated reader cannot substitute a shorter check or inspect
individual routes. Pass `0` explicitly for a check at observation time.

For export reminders negotiate `group_exports_v1` and call
`Client::group_exports(owner, &inventory, max_age_seconds)` on the same
host. The reader checks sample time, requested age limit, membership,
observed Draft generations and matching count. Refresh the inventory
after settings changes. A blocked member contributes no match. A matching
receipt can outlive the archive: verify the file separately before relying
on it. This reader never receives a key, archive path or digest.

For overlap review, negotiate `group_writers_v1` and call `Client::group_writers` with the trusted owner and inventory. Review `outside_selection` counts and the selected UUIDs in `shared_with`. The client checks membership, access types and reciprocal overlaps. Two Bays referencing the same original must include each other and agree on other potential writers, even if only one still matches its enrolled folder. An unavailable member or inconsistent result requires a fresh review. Membership revision does not freeze the filesystem or workspace settings. Even a complete scan with zero overlaps leaves external writers unknown; it never authorizes a move.

**Back up the entire selection.** Stop every member, finish pending updates and keep outside writers stopped. One Live, unavailable, busy or inconsistent member blocks the group. If a default, followed profile or workspace setting changes after preview, Bay refuses the backup without adopting the change. Inspect `bay config refresh --id ID -n`, resolve the pending input and preview the group again. Use private, absolute paths outside the registry and original folders. Keep the key separately from the backup.

```sh
bay group backup backend --key "$keys/recovery" --out "$disk/backend.bay" -n
bay group backup backend --key "$keys/recovery" --out "$disk/backend.bay" --confirm PLAN
# Use backup_sha256 from the successful backup receipt, kept separately.
bay verify --key "$keys/recovery" --sha256 "$backup_sha256" "$disk/backend.bay"
bay group compare backend --key "$keys/recovery" --sha256 "$backup_sha256" "$disk/backend.bay"
bay import --key "$keys/recovery" --sha256 "$backup_sha256" --out "$disk/inspect" "$disk/backend.bay"
```

One authenticated archive contains the reviewed membership and revision, portable settings, each project, private home with the usual exclusions and retained local history. Bay holds all member locks and verifies the encrypted kit before publishing. It adds no checkpoint and does not prune history. Import publishes `group.json` and one inert directory per UUID together, never a partial group or active registry. A group kit is not a single-Bay fork. It does not include host originals, shared tool binaries, image layers, external volumes, live memory, credentials from the broker or access grants. Keep the toolchain and independent recovery material separately. A different filesystem alone does not prove a different failure domain.

Check `space.archive_bytes` against `space.available_bytes`. The preview
reads the eligible files across the whole selection and counts the group
header and encrypted frames without creating an archive. `shortfall_bytes`
includes the 256 MiB free-space reserve. Free space isn't reserved or
part of the approval ID. Confirmation measures again before staging,
refuses a shortfall and checks the reserve after writing. This estimates
the backup file, not filesystem allocation, quotas or space to unpack it.

Before confirming, save `review.members[].external_tools` with each
member UUID in your private recovery notes. These are SHA-256 measurements
by staged slot, including standalone executables. Keep matching trusted
artifacts separately. Changing a measured tool requires a fresh preview.
An empty map says nothing about system tools or dependencies inside a guest
image. The measurements are not installation approval or proof of origin.

**Take a shared tool set to another machine.** Stop the group and
export a separate, **unencrypted** directory outside projects and Bay
storage. Executables are stored once per SHA-256 even across different
tool slots. Inspect the selected UUIDs, generations, total artifact bytes
and intended destination. Keep `review.index_sha256` independently.

```sh
bay group bundle "$group" --revision 3 --out "$disk/tools" -n
bay group bundle "$group" --revision 3 --out "$disk/tools" --confirm "$bundle_plan"
# No registry or running workspace required on the receiving machine.
bay tool verify --group-bundle "$disk/tools" --sha256 "$index_pin"
```

Use the source UUID in the verified `index.members` to find the matching
`manifest_sha256` and the **new** UUID in your fork receipt. Compare against
the group backup review: tool export and data backup are separate operations.
`review.expected_tool_index_sha256` in the data preview and
`expected_tool_index_sha256` in the successful backup receipt must match
the separate tool bundle's `index_sha256`. Use that independently saved
value for `--sha256`. It covers group identity, revision, member UUIDs,
settings generations and per-member host recipes. A different value means
the two sets don't match; review again rather than mixing them. A null
value means either no staged host tools or `--skip-tool-check`, **not**
that any bundle is acceptable. The archive alone cannot recover this pin.
A null manifest means no staged host tools; `guest_image` means recover the
image separately. System tools, profiles, login state and grants aren't
included. Install only after reviewing the destination and exact recipe:

```sh
bay recipe --id "$new" --install "$disk/tools/$source.toml" --artifacts "$disk/tools" \
  --manifest-sha256 "$member_pin" -n
bay recipe --id "$new" --install "$disk/tools/$source.toml" --artifacts "$disk/tools" \
  --manifest-sha256 "$member_pin" --confirm "$install_plan"
```

Each backup or export review measures shared objects once per unchanged
object identity, checking each slot separately. Preview never supplies
cached measurements to confirmation. Standalone files are always hashed
individually, even if another member uses identical bytes.

Installation is per workspace, not a group-wide change. If export output
was lost, verify the destination with the original index pin instead of
repeating confirmation. Don't trust a replacement pin stored beside the copy.

**Lost the tool store?** You can still rescue stopped Drafts. Add
`--skip-tool-check` to both `group backup` commands, preview again and
confirm only the new plan. This skips executable measurements for the
**whole group**, even for intact tools. Expect `skip_tool_check: true`
in the review and publication receipt and `external_tools: null` on
each review row. Tool changes alone no longer invalidate that review.
The archive still excludes executables from the host tool store.
Membership, custody, history, approved profile and file checks still
apply. Use `bay import` for inert inspection; recover trusted tools
separately. This option does not relax launch, recipe or migration checks.

Keep both key and output outside the registry and every member's original
and shortcut folders. Group Backup and Compare check path prefixes and
visible ancestor directory identities. This can catch a second mount of
a protected folder, not ancestors hidden above a mounted subtree. Keep
media on separately controlled storage. Before publishing, Bay checks the
reviewed members, key revision and output directory again. A changed review
cancels publication. Store `backup_sha256` separately to distinguish this
exact kit from a different valid backup of the same group. Use `--sha256`
with `bay fork` as well when recovering a single member.

**Is every current Draft still covered?** `group compare` uses absolute
paths and the independent kit digest. Stop the whole selection and pause
outside writers. Bay locks every Draft, checks saved history and pins,
then compares current export data against the authenticated kit without
extracting it. One changed member, a busy Bay or even reverting membership
to the same set under a newer revision prevents a match. Success covers
only exported contents during this walk, not excluded local state,
unapproved settings or independent recoverability. `group receipt --compare`
instead checks a **recovered fork**.

If the archive was published but the reply was lost, keep the key and use
`bay verify --receipt --key KEY ARCHIVE` to recover the inventory and
ciphertext digest. A recovered digest is not independent proof of origin.

### Recover the entire group as offline Drafts

Recover the group into a **new, nonexistent registry**. The output's parent must already be private (0700). Use absolute paths and the digest from the trusted backup receipt. The original registry need not exist.

```sh
bay group fork --key "$keys/recovery" --sha256 "$backup_sha256" --out "$disk/new-registry" "$disk/backend.bay" -n
bay group fork --key "$keys/recovery" --sha256 "$backup_sha256" --out "$disk/new-registry" "$disk/backend.bay" --confirm PLAN
BAY_HOME="$disk/new-registry" bay group show backend
BAY_HOME="$disk/new-registry" bay ancestry --id api
```

A whole-group fork creates a **new directory**, not a mounted vault. Use trusted encrypted storage for its destination and staging parent. A reserved vault name, backing directory or path beneath either is refused. To restore into an already mounted Bay vault, use a separate `bay fork --member` for each selected workspace; this does not rebuild group membership.

The preview authenticates and privately extracts the whole kit. Confirmation prepares all members before publishing the registry in one no-replace rename. Budget failures, unsupported barriers and collisions cannot publish a subset. Allow room for extracted files and each new Beginning. The group keeps its name and membership under new UUIDs. Each Bay starts offline with a shell, private files and separate ancestry. Reinstall tools and approve settings before use. If the reply is lost, inspect `group-fork.json` in the new registry for the old-to-new ID mapping. Never assume a failed reply means the output is absent.

Before returning the review and again before publication, Bay checks
that the destination still has its reviewed parent, the new registry
name is still vacant and the selected key has not changed. If storage
moves during preparation, inspect the destination and preview again.

Bay attempts to remove temporary plaintext before sending the preview or
receipt, even when the client is slow. A cleanup warning or interruption
during extraction can leave a private `.bay-group-*` directory beside the
destination. Protect that directory like the recovered files. Do not
mistake it for a complete recovery or delete the published registry.

**Mixed barriers:** the new registry has no runtime images. By default missing images block recovery. Add `--defer-images` to both preview and confirmation to keep each original barrier and exact image pin without installing it. Review `members[].barrier` and `requires_image_install`. This is offline file recovery, not a boot test. Install the matching image in the **new** registry before opening an image-backed Bay. The flag never substitutes Process, imports a VM disk or grants access to an old registry. A changed flag requires a new approval.

This is a fork, **not a move**. It does not revoke the old registry, authorize shared writers or transfer live terminals. Keep the old archive independently.

If confirmation was interrupted, check the destination **before retrying**.
A published registry can outlive a lost terminal reply. If Bay reports
uncertain durability, keep the archive and key even if the receipt is
readable: the check cannot prove survival across power loss. Supply the
plan ID you approved and the separately saved digest, not values copied
from the destination:

```sh
BAY_HOME="$disk/new-registry" bay group receipt --plan-id PLAN --sha256 "$backup_sha256"
```

This read-only check compares the saved mapping with the initial group
revision, current UUIDs, owner, per-member receipts and original names
and IDs in the archived settings. It checks all retained ancestral
checkpoints without waiting for a history writer or finishing interrupted
work. Busy or unsettled ancestry, a changed selection or a missing
member fails the check. Bay checks the registered directories against
the locks it acquired, not just the names printed on the receipt.
Replacing a member directory under the same UUID during the check can
invalidate the result. Keep other writers stopped.
Renaming a recovered Bay is fine: the receipt
returns the original name. It does not verify today's working files.
Inspect the registry and independent archive instead of overwriting it.
This is local consistency evidence, not a signature or a transfer of authority.

**Before opening the recovered group**, check every recovered project
and private home against the original encrypted kit. Keep all members
stopped and outside writers idle. Use the independently saved digest:

```sh
BAY_HOME="$disk/new-registry" bay group receipt --plan-id PLAN \
  --sha256 "$backup_sha256" --compare "$disk/backend.bay" --key "$keys/recovery"
```

`comparison: matched` means the source membership, current project and
home trees, archived settings and inherited history matched the kit
during the scan, including permissions, modification times and links.
Bay streams the comparison without extracting a second plaintext copy.
An added file, even one excluded from ordinary backups, can prevent a
match. A refusal does not erase changes or prove damage. Inspect the
differences or recover separately; **do not overwrite the working copy**.

Renaming a restored Bay does not change the archived settings. The
check does not compare the new registry's active policy or new timeline,
test a boot, authorize a move or prove storage independence. Use
`bay group check NAME` to check local readiness separately.

After reinstalling the approved host tools, add the **original backup
receipt's** non-null `expected_tool_index_sha256` to the same comparison:

```sh
BAY_HOME="$disk/new-registry" bay group receipt --plan-id PLAN \
  --sha256 "$backup_sha256" --compare "$disk/backend.bay" --key "$keys/recovery" \
  --tool-index-sha256 "$index_pin"
```

Look for `staged_host_tools` under `coverage`. Bay checks each recovered
UUID against its original member, using the archived settings generation
and today's installed recipe. Missing, extra or changed slots fail the
whole comparison. No old registry or executable media is needed. This
doesn't test guest images, system packages, credentials or execution.
Without the flag, a successful comparison covers data only.

### Recover just one group member

Use `bay verify` to find its UUID, even for a one-member kit. Pick a new name on the recovery host.

```sh
bay fork api-recovered --key "$keys/recovery" --member "$uuid" "$disk/backend.bay" -n
bay fork api-recovered --key "$keys/recovery" --member "$uuid" "$disk/backend.bay" --confirm PLAN
bay ancestry --id api-recovered
```

Bay checks **the entire encrypted kit**, including members you did not select, but extracts only the selected member. A different kit invalidates approval. As with a single-project fork, install the exact image first or use `--defer-images` on both calls for offline file recovery. Bay preserves the barrier and refuses to run with a missing or different image. You get a fresh offline identity and shell, independent Beginning and retained ancestry. The original group, bindings, peer channels and grants do not follow. This is a fork, not a handoff.

## Recreate settings without copying a project

Use **`bay kit`** to start a *new, empty* Bay with the same approved profile files, barrier and local checkpoint and shutdown rules. Use `bay export` instead to keep your project, private home and history. A settings kit cannot recover unfinished work. This feature is newer than the frozen D6 evaluation kit.

**On the source host.** Stop the Bay. Prepare independent private directories (`0700`, absolute paths, no aliases) for keys and archives, outside the registry, project trees, bindings and tracked profile sources. Generate new keys once, not on each backup. Keep the signing key on the source. Give the receiving operator the printed public key over a trusted channel and the recovery key separately from the archive.

```sh
umask 077
bay keygen "$keys/settings.key"
bay profile keygen --out "$keys/settings.pem"  # prints the public signer
bay kit export --id demo --key "$keys/settings.key" --sign-key "$keys/settings.pem" \
  --out "$disk/demo.kit" -n
bay kit export --id demo --key "$keys/settings.key" --sign-key "$keys/settings.pem" \
  --out "$disk/demo.kit" --confirm "$export_plan"
```

Read `review.inventory` before confirming. `source` and `generation` identify the approved lock, not pending changes. `pins` are fixed snapshots, even for followed profiles. The kit includes the originally approved text of managed and seed files, **not** local edits. Profiles can contain startup scripts and arguments. Treat the kit as sensitive. It contains the reconciled broker decision history, not usable routes, authentication headers or a record of every historical settings revision.

- `dependencies` lists the Linux host requirements, pinned provider image and standalone executable hashes. Save [a separate tool bundle](#rebuild-a-toolchain) if any tools are listed. The image, host `/usr`, Bay installation and tools are **not embedded**.
- Search tags stay local by default. Add `--include-tags` to **both** export commands to carry the approved workspace tags. Check `review.inventory.tags`: these labels appear in plaintext in host reviews and recovered settings. Pending edits don't travel. Restore installs the labels on the new UUID, not the old name or group memberships. Older readers may reject a tagged kit.
- No sealed records by default. Repeat `--sealed UUID` on both commands to include specific portable, unwithdrawn age ciphertexts. This is an audited export. The original recipient can still decrypt each copy independently of Bay. Revoking future exports cannot recall copies already sent. The total signed payload is limited to 32 MiB.
- The output must be new. A failed or interrupted confirmation can consume the approval. If a file exists, verify it before deciding whether to export again. Never delete the previous known-good copy to make room for a retry.

**Back up the inputs named by retained checkpoints.** Instead of listing
individual `--sealed` IDs, add `--sealed-history` on both commands.
Compare `review.sealed_history` and the recipient and ciphertext digests
in `review.inventory.sealed`. A revision used by several points travels
once. Unreferenced inputs stay out. A changed history needs a fresh review.
An empty selection, missing or mismatched ciphertext, local-only record,
pending or completed withdrawal, or kit over 32 MiB refuses the whole
selection. To export a subset, review individual IDs instead.

**Take one checkpoint's inputs.** Use `--sealed-history --point POINT`
on both `kit export` commands. Check the selected ID and `manifest_sha256`
in `review.sealed_history` before confirming. Even if two saves reference
the same inputs, approval is for one specific manifest. A later local-only
save does not block exporting a retained portable save. The selected
checkpoint cannot contain any local-only or withdrawn references. This
chooses the inputs only: settings are still the current approved settings,
not a reconstruction of historical preferences.

The kit still contains **no checkpoints or decryption keys**. Save the
project archive separately. Keep the reviewed history digest to identify
the selection. Plain `kit verify` checks the signed inventory alone.

**Does a saved kit still cover my checkpoints?** On the stopped source
or a restored Bay with the same UUID, run:

```sh
bay kit verify "$disk/demo.kit" --key "$keys/settings.key" --signer "$public" \
  --sealed-history "$source_uuid"
```

`verified_checkpoint_inputs` compares each distinct reference in current
history to a signed ciphertext. Additional members count as `extra_revisions`.
A different source, no retained references, a missing member or a conflicting
digest fails the command. Older or individually selected kits can pass if
they cover every reference. This works even if the original input store is
offline. It does not test decryption, grant access, restore anything or
require an unchanged project. Use `--records` for the separate comparison
against copies restored into a new, empty Bay.

**Only recovering one save?** Add `--point POINT` to the command above
or to the fork check below. This is useful if a later checkpoint uses a
local-only input. The report names the selected point and its
`manifest_sha256`, not a whole-history digest. All references on that
point must match and at least one must exist. Success says nothing about
other saves. Omit `--point` before relying on a kit for the entire history.

**Only the fork survived?** After recovering the workspace archive into a
new registry, stop the fork and use its **new UUID** with `--ancestry`:

```sh
bay kit verify "$disk/demo.kit" --key "$keys/settings.key" --signer "$public" \
  --sealed-history "$fork_uuid" --ancestry
```

Check `verified_checkpoint_inputs.workspace` (fork) and `source` (kit
issuer's workspace). Bay compares the signed members with the inherited
checkpoint references, not the new Beginning or the source's current
files. A missing ancestor or a kit for a different source fails. No
original registry, local ciphertext inventory or input identity is
needed. This verifies coverage only; it does not install any input.

**Keep a private record of your launch commands.** Add `--include-entries`
to **both** export commands. `review.entry_archive` gives the main kind
and number of named shortcuts. The encrypted kit includes the approved
effective entry and presets (including arguments and working directories),
not unreviewed edits. By default these definitions are omitted. Profile
snapshots can still contain their own commands, even when overridden.
Do not put credentials in arguments.

```sh
# Sensitive JSON: inspect only in a private host terminal.
bay kit verify "$disk/demo.kit" --key "$keys/settings.key" --signer "$public" --show-entries
```

`approved_entries.entry` and `approved_entries.entries` correspond to
`[entry]` and `[entries.NAME]`. A kit without definitions refuses this
request. Restore never activates these saved commands. Keep the archive.
After restoring, inspect the new project, tools and paths, then manually
copy only the settings you trust into its workspace preferences and
review `bay config refresh -n`. **A new Bay has no previous command
receipts.** Reinstating a one-shot command can repeat an external action.
Native conversation pointers are not included either.

For a copyable **TOML fragment** instead of JSON, use this separate
verification in a private host terminal:

```sh
bay kit verify "$disk/demo.kit" --key "$keys/settings.key" --signer "$public" --entries-toml
```

Inspect each argument, including escaped characters. Replace the existing
`[entry]` and all `[entries.NAME]` tables in the destination `bay.toml`
with only the definitions you trust. Don't append duplicate tables or
redirect over your preferences. Keep the complete file within 1 MiB.
Compare active and proposed settings with `bay config explain --sources`
before reviewing `bay config refresh -n`.
Printing the fragment neither changes the workspace nor starts a command.

**On the destination.** Use an initialized registry. Check the signer against your independent copy. A valid signature identifies the signer, not the latest version or the safety of a shell startup file. Compare `inventory_and_policy_sha256` with the saved review. In a private terminal use `--show-profiles` to inspect the approved text, including scripts, before authorizing installation.

To reject a different kit from the same signer, save
`review.inventory_and_policy_sha256` from the trusted export preview
separately (`inventory_and_policy_sha256` after successful export).
Pass it as `--inventory-sha256` to **every** verify and restore invocation,
including preview and confirmation. A mismatch stops before showing
private entries or profiles or installing anything. This is a lowercase
digest of the signed inventory and policy, including the inventory's
ciphertext pins, not a hash of the encrypted archive. It checks your
selection, not whether a newer backup exists.

```sh
set -- "$disk/demo.kit" --key "$keys/settings.key" --signer "$public" \
  --inventory-sha256 "$saved_digest"
bay kit verify "$@"
# On the destination, check any pinned image without starting it:
bay kit verify "$@" --check-image
# To reuse installed tools, check the local store before restoring:
bay kit verify "$@" --check-store
# If the kit lists standalone tools, check its companion recipe bundle:
bay kit verify "$@" --bundle "$disk/toolkit"
bay kit verify "$@" --show-profiles
bay kit restore fresh "$@" -n
bay kit restore fresh "$@" --confirm "$restore_plan"
bay plan fresh
bay open fresh
```

Kit verification, Restore and key rotation release registry locks before
printing. If a reply stalls, inspect the reviewed Restore UUID with
`bay plan` or verify the new kit with the new key from another terminal.
Don't repeat a write to recover its output.

`--bundle` checks a complete `bay recipe --bundle` directory against
the canonical `tools.toml` reconstructed from the signed kit. It checks
the exact barrier and tool slots, not just the presence of binaries.
Read `verified_bundle` for the manifest digest, unique executable count
and bytes. Extra files, unsafe permissions, edited manifests and
mismatched executables fail the check. Omit this flag for a kit with no
standalone tools. No installation, launch or approval occurs.

For shared media, use the independently saved index pin instead of
`--bundle`:

```sh
bay kit verify "$@" --group-bundle "$disk/tools" --index-sha256 "$index_pin"
```

Bay checks the whole directory, including other members' executable
bytes. `verified_group_member` reports only the signed kit's source UUID,
generation, exact recipe digest, slots and index pin. A different member
or generation fails even when the binaries match. The kit signer does
not vouch for other members. To install, use `--artifacts "$disk/tools"`
with `kit restore`; Restore checks only the signed kit's requested pins,
not the entire group.

By default verification needs no installed image. `--check-image`
uses the same local settings and image checks as a fresh offline shell
restore. `image_check.status` is `not_required` for Process or `verified`
for a matching image. Missing or changed images fail; install the exact
approved image before retrying. For Full VM the image pin includes the
QEMU launcher: a missing or changed `BAY_QEMU` binary fails the check
even if the boot files match. This does not boot a guest, check staged
workload tools or prove the provider can run here.

For staged tools, add `--artifacts "$disk/toolkit"` to both restore commands. Restore refuses missing or changed dependencies. Review the new name, proposed UUID, storage warning and changes. Do not reuse the export approval.

`--check-store` inspects only the executable digests in the signed kit.
`store_check.tools` maps slots to digests. `verified_artifacts` and
`artifact_bytes` count each distinct executable once. `not_required`
means no host tools were requested, not that guest tools were checked.
Missing or changed tools fail verification without printing the inventory.
You can also check the external bundle and image in the same command.
This does not create pins, reserve space or authorize a restore.

**Restoring another Bay on the same host?** If all approved tool digests
are already in the destination registry, use `--from-store` instead of
`--artifacts` on both restore commands. Check `review.from_store` before
approving. Bay verifies the objects at preview and again at installation,
then creates private pins without copying executable bytes. Missing or
changed objects stop the restore. Bay never searches your PATH or falls
back to the bundle. To switch sources, preview again. Omit both options
when the kit requests no host tools.

**What changes:** a new UUID, Draft, empty Beginning, shell in the project root, network off, per-Bay settings approval, no binding, no exchange, no automatic agent, no inherited grants or peers. The old entry kind and network mode are inventory, not launch instructions. Imported immutable profile revisions never advance local channels. Review profile updates and change entry settings separately. Startup files may execute on first open.

**After an interruption:** check `bay status --id UUID` for the reviewed UUID before retrying. A published workspace missing its registration needs `bay registry backfill -n` and separate approval. A pre-publication failure can leave unused immutable objects and private staging data, not a second running Bay. Recovered `kit-records/` under the host workspace record holds the inventory, `policy.json` and any `<revision>.age` files. These are inert, not agent files, reissued grants or newly exportable sealed revisions. Keep the original kit; later workspace exports do not carry this directory.

**Change the settings recovery key without the signing key.** In an
initialized registry, use the original kit, independently trusted public
signer and saved inventory digest. Choose a new output in a private
directory outside the registry.

```sh
bay keygen "$keys/next"
set -- kit rekey "$disk/demo.kit" --key "$keys/settings.key" --new-key "$keys/next" \
  --signer "$public" --inventory-sha256 "$saved_digest" --out "$disk/next.kit"
bay "$@" -n
bay "$@" --confirm "$rotation_plan"
bay kit verify "$disk/next.kit" --key "$keys/next" --signer "$public" \
  --inventory-sha256 "$saved_digest"
```

Check the source UUID and destination in the preview. Confirmation
checks both keys, signed contents and destination again. Bay reads back
the encrypted copy before publication and does not replace files.
This preserves the original signature and sealed copies, not a new
approval for the recipient. It does not change any inner age identity,
grant, workspace, checkpoint key or old backup. Keep the original until
you have independently tested recovery. Old keys still unlock old copies.

**Check the recovered records together.** Stop the destination and use
its new workspace UUID, even after a rename. Supply the original signed
kit, its recovery key and the independently trusted signer:

```sh
bay kit verify "$disk/demo.kit" --key "$keys/settings.key" --signer "$public" \
  --records "$new_uuid"
```

`verified_records` compares the exact stored inventory, policy history
and every selected encrypted copy against the authenticated kit. Missing,
extra or changed records fail the check. No age identity is needed. This
checks stored bytes only, not decryptability, current profiles, project
files or the origin of the receiving workspace. Use the same Bay version
that wrote the restored inventory; formatting changes count as differences.

During restore, Bay reads back each seed's contents and permissions in
the unpublished private home. A mismatch stops publication. After
publication, seeds are yours: checks don't read them, and removing a
seed doesn't ask Bay to recreate it.

**Before first open**, compare the stopped installation itself, not just
its records. Use the new UUID from the restore review if the reply was lost:

```sh
bay kit verify "$disk/demo.kit" --key "$keys/settings.key" --signer "$public" \
  --inventory-sha256 "$saved_digest" --records "$new_uuid" --check-installed
```

`verified_installation` requires the fresh offline Draft preferences,
first-generation lock resolved with current defaults and image, approved
profile revisions and managed files, shared tool pins and their executable
bytes, and storage budget. Extra tool slots and standalone replacements
fail even if they run the same program. No companion bundle is needed.
Even a rename, a preference comment or a defaults change can invalidate
this strict comparison. Inspect differences;
don't overwrite later work to make the check pass. Use `--records` alone
after customization. Neither check verifies mutable seed files, project
contents, independent custody, credentials or whether a launch will succeed.

**Check one recovered input** while the new Draft is stopped. Use `inventory.source` and the matching `inventory.sealed[]` revision and `ciphertext_sha256` from the independently signature-verified `bay kit verify` result, not from a local directory listing. Get the original slot from your trusted source records.

```sh
bay sealed verify "$revision" --id fresh --kit-source "$source_uuid" --slot schema \
  --ciphertext-sha256 "$ciphertext_digest" --identity /private/recovery.key \
  --age /usr/bin/age --age-sha256 "$pin" -n
bay sealed verify "$revision" --id fresh --kit-source "$source_uuid" --slot schema \
  --ciphertext-sha256 "$ciphertext_digest" --identity /private/recovery.key \
  --age /usr/bin/age --age-sha256 "$pin" --confirm "$plan"
```

The [same native identity rules](#keep-an-encrypted-input-outside-the-workspace) apply. Bay checks the exact encrypted copy and the **original** UUID inside it. The **new** UUID owns the audit record, not the input or an export permission. `sealed list` does not acquire an entry. This command checks the supplied pin, not the kit signature; always verify the signed kit separately.

## Rebuild a toolchain

`bay recipe --id demo` prints a versioned Linux TOML recipe for the current provider, pinned image and staged OMP, Pi and Gents binaries. Save it **outside** the project. The recipe contains no installer, account or executable bytes. On another computer, prepare the same provider and place independently approved standalone binaries in a private directory named by their SHA-256 digests.

An explicit recipe review rehashes staged executables even when cached
file metadata matches. If a shared digest disagrees or a file changes
during measurement, inspect `bay tool verify --id demo` before retrying.
Bay does not adopt the unexpected bytes as a new pin.

```sh
umask 077
bay recipe --id demo > "$lab/tools.toml"
bay recipe --id recovered --install "$lab/tools.toml" --artifacts "$lab/binaries" -n
bay recipe --id recovered --install "$lab/tools.toml" --artifacts "$lab/binaries" --confirm "$plan_id"
```

Installation replaces the staged set atomically. It refuses implicit omissions, changed pins and provider mismatches. It does not change the selected entry. MicroVM tools come from the image, not injected host binaries. The recipe is not a snapshot of host `/usr`.

**Take the binaries with you.** On the stopped source, use a new destination under a private directory outside Bay and every project. Review the distinct artifact bytes and SHA-256 pins. The bundle is **not encrypted**. It contains `tools.toml` and one copy per executable digest, not your project, profiles, login state, VM image or startup policy. Transfer it through trusted storage and compare pins with your independent source review before approving installation.

```sh
bay recipe --id demo --bundle "$disk/toolkit" -n
bay recipe --id demo --bundle "$disk/toolkit" --confirm "$bundle_plan"
# Use manifest_sha256 from the original review, kept separately from the bundle.
bay tool verify --bundle "$disk/toolkit" --sha256 "$manifest_pin"
bay recipe --id recovered --install "$disk/toolkit/tools.toml" --artifacts "$disk/toolkit" \
  --manifest-sha256 "$manifest_pin" -n
bay recipe --id recovered --install "$disk/toolkit/tools.toml" --artifacts "$disk/toolkit" \
  --manifest-sha256 "$manifest_pin" --confirm "$install_plan"
```

`bay tool verify --bundle` needs no registry. It checks the exact manifest
bytes and every distinct executable against the source review without
running anything. Use a private directory with just the exported files.
Unexpected entries, missing or changed artifacts and links fail verification.
This does not establish who made the bundle, approve installation or prove
the tools will run on the destination. Keep the source pin independently;
a digest supplied by the same untrusted copy is not a trust anchor.
If an executable is missing, unreadable or mismatched, Bay identifies
the tool and expected SHA-256. Replace the input from trusted storage,
not by changing the manifest to match the file you found.
Use `--manifest-sha256` on both installation commands. Bay checks the
exact bytes it parses on each invocation. Omitting that flag cannot reuse
a pinned approval. Installation verifies the named artifacts, not other
files in the directory. Repeat bundle verification to check for extras.

**Which tools are installed?** Select a stopped Bay in `bay -i` and
press **V** or search `:staged tools`. In plain mode type `tools`.
Bay hashes the selected installation without launching anything. Compare
the full digests with your trusted records. This view does not inspect
system tools or tools inside a guest image. Lowercase **v** still cycles
the barrier filter; **V** inside History checks fork ancestry instead.

Each shared tool shows its **expected** digest, even if the object is
missing or unverified. A standalone executable has a measured hash, not
a shared pin. A bad descriptor has no trustworthy digest; Bay still
checks the other known slots. Unknown filenames or an unsafe tool directory
block the inventory. For a missing shared object, compare the digest with
your backup before reviewing `bay tool restore`. Never interpret a partial
report as an installable recipe.
On host-tool barriers, recipe reviews, signed settings exports and group
backups refuse unknown slot names rather than omitting them from recovery
instructions. VM recipes exclude dormant host tools retained after migration.
Back those up before switching to a guest image. Preserve
unexpected files separately and inspect the stopped installation before
retrying. If you cannot reconstruct it, `group backup --skip-tool-check`
can still save data without claiming a tool inventory.

**Before changing staged tools**, review `bay policy list --id demo`.
A service grant covers every process in the workspace. Withdraw saved
routes, including expired ones, with `bay policy revoke --all --id demo`
before installing, removing, replacing or rolling back executables. This
does not remove account definitions. After checking the new versions,
review needed routes again with `-n`; old grant previews no longer work.
A required route blocks normal startup until explicitly granted again.
Inspecting a recipe, exporting a bundle or restoring missing bytes under
the same exact pin does not change the approved tool set.

**Reuse a tool already on this machine.** If another Bay in this registry
has the version you want, or a previous shared version hasn't been pruned,
you don't need its original installer. Check the digest against your trusted
record first. A match in `bay tool list` alone isn't approval.

```sh
bay recipe --id demo --add pi --from-store --sha256 "$pin" -n
bay recipe --id demo --add pi --from-store --sha256 "$pin" --confirm "$review"
```

Use `--replace` instead of `--add` for an occupied slot, including when
rolling back. For a complete compatible recipe, substitute `--from-store`
for `--artifacts DIR` with `--install FILE`. Review `from_store: true`
and the proposed pins. Changing the source requires a new review. Bay
checks the local objects at preview and activation, without downloading,
copying executables or silently restoring missing objects. If a pin is
missing or damaged, the installation stays unchanged. Keep independent
backups: unreferenced versions can be pruned, and changing an executable
does not undo changes it made to your data.

**Upgrade one tool.** Stop the Bay. Keep a verified offline bundle of the
old tools for rollback. Obtain the new executable's SHA-256 from a trusted
source. For a tool already staged in this Bay, you need only the replacement
file, not another copy of the other executables:

```sh
bay recipe --id demo --replace omp --from "$lab/new-omp" --sha256 "$pin" -n
read -r review
bay recipe --id demo --replace omp --from "$lab/new-omp" --sha256 "$pin" --confirm "$review"
```

Compare the installed and proposed pins before confirming. Reopen and test
the new version before wider use. To roll back, repeat the review with the
previous digest and its file from the offline bundle. The original approval
cannot be reused. This changes neither the startup command nor the private
home. The replacement uses the shared tool store. A standalone sibling
remains standalone. Other Bays and retained Trials keep their versions.
If interrupted during replacement, inspect `bay recipe --id demo` before
retrying. Even if the old version remains, start a new review. Use a
complete recipe with `--install` to change several tools together.

**Add or reinstate a tool.** For a stopped Process, Container or gVisor
Bay without Pi, withdraw service grants and review the executable against
an independently approved digest. This also works for the first tool.

```sh
bay recipe --id demo --add pi --from "$lab/pi" --sha256 "$pin" -n
read -r review
bay recipe --id demo --add pi --from "$lab/pi" --sha256 "$pin" --confirm "$review"
```

Choose `omp`, `pi` or `gents`. An occupied slot requires `--replace`.
Adding a tool does not make it the startup command or grant service
access. To undo a removal, supply the previous digest and verified file
from your bundle. This reinstalls it as a shared tool, even if it used to
be standalone. Sibling installations stay in place.

**Remove one tool.** Stop the Bay and withdraw service grants. Keep a
verified bundle for rollback, especially for a standalone executable:
removing its installation deletes the private binary. Change the startup
entry first if it uses that executable. Check scripts yourself: Bay cannot
infer indirect dependencies.

```sh
bay recipe --id demo --remove omp -n
read -r review
bay recipe --id demo --remove omp --confirm "$review"
```

Compare the `installed` and `proposed` pins before confirming. No manifest
edit or artifacts directory is needed. Other tools stay in place, including
standalone siblings. Shared bytes remain in the store. If interrupted,
inspect `bay recipe --id demo` before making a new review.

**Remove during a full install or roll back.** Save the original recipe
as a private file (0600) and edit a separate copy to omit one tool. Use
the absolute registry path below. Each preview needs its own confirmation;
repeat the same command with `--confirm PLAN_ID` instead of `-n`.

```sh
bay recipe --id demo --install "$lab/without-omp.toml" --artifacts "$BAY_HOME/tool-store" --remove omp -n
bay recipe --id demo --install "$lab/tools.toml" --artifacts "$BAY_HOME/tool-store" -n
```

The second command previews rollback after removal or an upgrade. This requires the previous objects to still exist; back up independently approved binaries, especially for old standalone installations. Removing a workspace pin does not delete shared bytes or another Bay’s pins.

New OMP, Pi and Gents installations share one executable per SHA-256 in `$BAY_HOME/tool-store`. Each workspace gets a private pin, not a writable link. Process, Container and gVisor open the approved object read-only. The host account and registry are trusted: Bay compares device, inode, size and change time at launch and rehashes changed objects. Missing or corrupt objects block launch. Stop affected workspaces and restore the exact verified bytes under the original digest with mode `0500`; never edit a running object. Recipe inspection rehashes the bytes. Old standalone installations remain private until replaced. No automatic object deletion or cross-account sharing.

**Check one stopped Bay while others keep working.** Run
`bay tool verify --id demo` or use its UUID to avoid scanning sibling
registrations. This is the same local inspection as **V** in `bay -i`.
The `staged` map reports each shared tool's expected SHA-256 and
`verified`, `missing` or `unverified` state. A `standalone` hash is a
measurement, **not** a comparison against a trusted pin. Inspect it
against a digest you obtained independently. Unreadable descriptors
are `invalid`. A partial report has `complete: false` and exits nonzero.
An empty map means no staged tools, not that system tools were checked.
This does not inspect guest images, run programs, list other references
or authorize repairs. Restore and Prune still require the whole registry.
A transfer hold or leftover controller endpoint blocks this inspection,
including in the dashboard and adapter. `bay group tools` marks that Bay
unavailable and omits its references from shared totals. Finish recovery
and repeat the check before relying on the figures.

**Check shared executables offline.** After stopping all runs, `bay tool verify` rehashes each referenced shared executable once, not once per Bay. The JSON groups pins by digest. `verified` means the object passed the local content, ownership and mode checks, not that the publisher is trustworthy. `missing` means no file was found. `unverified` means Bay could not verify the existing path. Either problem returns a nonzero exit status after reporting all digests. An unreadable pin or busy workspace prevents a complete inventory. This check excludes unreferenced objects, private standalone executables and tools inside VM images.

**Check rollback copies too.** `bay tool verify --all` also verifies unpinned objects still in the shared store. An empty `pins` array means no registered workspace, quarantined Bay or retained Trial currently pins those bytes. Compare the returned digests with your saved recipes: Bay cannot detect an absent object that nobody pins. Unexpected filenames make the command fail without printing those names. No executable is launched, repaired or deleted.

Bay verifies the published tool directory, manifest and artifact bytes
again after syncing its parent. If final verification fails, keep the
source and investigate the destination. Bay won't remove a replacement
or report the export as successful. Verify again on the receiving host.

**Lost a receipt?** Do not replay confirmation. For a published bundle,
use `bay tool verify --bundle DIR --sha256 MANIFEST_PIN` with the pin
saved at preview. After Restore, find the digest in `bay tool verify`;
after Prune, check that `bay tool list` no longer includes it. If storage
sync failed, a visible change alone does not establish durability.

**Recover a missing executable.** Stop all Bays and Trials in the registry. Use a digest from an independently verified recipe and a matching binary from your offline bundle. Review every listed workspace, Trial and trashed Bay: restoring the object makes it available to all those pins. This does not launch anything or change permissions granted to the tools.

```sh
bay tool restore "$sha256" --from "$disk/toolkit/$sha256" -n
bay tool restore "$sha256" --from "$disk/toolkit/$sha256" --confirm "$plan_id"
bay tool list
```

Repeat for each missing digest. Restore checks the staged copy again before publishing it. It never replaces an existing file or link, repairs a damaged pin, or changes the selected version. If the destination is occupied, preserve and investigate it separately. A complete `tool list` requires every referenced executable to be available.

**Free a shared executable.** Stop all workspaces and Trials in this registry first. Make sure all storage is present. `bay tool list` reports logical `bytes`, filesystem `allocated_bytes` and the workspace/Trial IDs and command names pinning each digest. Pick one object with an empty `pins` list. Preview and receipt show allocation before unlink, not guaranteed savings: open handles, shared extents and snapshots can retain blocks. Finish pending transfers, migrations and settings changes and recover abandoned runtimes before pruning. Keep an independently verified copy for rollback: external recipes, backups and offline registries do not count as pins.

```sh
bay tool list
bay tool prune "$sha256" -n
bay tool prune "$sha256" --confirm "$plan_id"
```

Confirmation rechecks the registry and locks every workspace and Trial. Even expired Trials retain pins until discarded. A busy workspace, missing registered workspace, unreadable pin, altered object or stale review blocks deletion. Pruning permanently unlinks **one** unused binary, not a recipe, project or checkpoint. Filesystem snapshots may retain its blocks. Reinstall from the independent copy if needed.

Files in the project or private home remain mutable and count toward
history, even if they look like tools. To compare the same executable
staged outside history, use the [guarded cost function](#what-does-process-cost)
with `cost --case tools --mib 1 --review`. After reviewing that **separate**
plan, run `cost --case tools --mib 1 --expect "${tools_plan_id:?review first}"`.
This measures a complete batch including Stop and a separate manual
checkpoint, not an interactive shell command.

## Change the runtime

`bay manifest --id demo` describes the stopped Draft as `bay.workspace.v1`. It identifies the generation, provider, fixed roots, tree fingerprints, history and profile-set digests. This is a comparison record, **not a backup**. It does not transfer authority. See the [portable workspace contract](../design/portable-workspaces.md).

`history.policy` shows effective triggers and retention. `history.retention` includes the byte budget and a fingerprint of the actual rolling order. A budget change or a pin and release that changes eviction order invalidates an earlier migration preview even when the project bytes and displayed timeline are unchanged.

**Keep manual startup.** A Draft with `entry.kind = "none"` at
`project:/` can move between all five barriers without selecting an
agent. Check `transition.entry` for the working directory,
`transition.previous_access` for permissions being turned off and
`transition.open_command` for the commands before and after the move.

- Process, Container and gVisor: `[]` means Open starts the runtime
  without a terminal. Use `bay shell` when ready.
- MicroVM: Open enters `/bin/sh -i` or reattaches.
- Full VM: Open attaches to the single `/bin/sh` terminal. Use `bay start`
  to start without attaching. Moving back to Process preserves `none`.

No running shell crosses the boundary.

**Change startup without losing the subfolder.** If a monorepo agent
normally opens in `services/api`, replace it with a shell there while
you check the destination's toolchain:

```sh
bay migrate --id demo --barrier container --oci "$digest" \
  --entry shell --cwd project:/services/api --key "$lab/key" --out "$lab/before.bay" -n
```

`--cwd` requires `--entry shell` or `--entry none`. With an explicit
entry but no directory, Bay starts at `project:/`. With neither flag,
Bay keeps a compatible entry and directory. The folder must already
exist in the Draft and have no symlink components. Full VM supports
only `project:/`. Repeat both options when confirming; a different
directory requires a new review. The rollback backup retains the old
entry, not the replacement.

Migration needs an existing project working directory without symlinks. A returning microVM can remember a different directory from its last terminal. If `transition.guest_resume_directory` is set, check that path too. A missing remembered directory blocks the move: restore it or review a different entry directory first. Keep the private home’s `.bay` directory owner-writable and inaccessible to other writers, even before the first manual guest terminal. Full VM requires manual entry or the default shell at project root. Switch custom commands and harnesses to the default shell before migration and verify the destination toolchain before re-enabling them.

A previously selected guest OMP or Pi conversation can still affect a switch to manual entry: the guest reads its old selection before changing it. Resolve ambiguous copies or a damaged header first. The check does not require a launchable transcript, replay messages or select a new conversation.

Use `bay remap --id demo /new/shortcut -n` then repeat with `--confirm PLAN_ID` to change where bare `bay` finds that Draft. This changes neither its data nor its Apply destination. The target directory must already exist. Live originals cannot be rebound this way.

The review binds the destination's device, inode and, where available,
creation time. Bay checks the same directory again just before committing
the new settings. If it moved or was replaced, inspect the folder and
preview again. A committed shortcut is still a path, not a lock against
future renames. `--clear` doesn't require the old directory to exist.

**Check `requires_fresh_routes` before confirming.** Moving or removing
a shortcut, toggling exchange or changing the name advances the approved
generation. Service grants do not follow it. Review required routes
before reopening. Transition previews and receipts describe a snapshot:
a stalled output pipe does not prevent another operation from proceeding.
Use the workspace UUID and generation to look up the exact receipt.

Check both ends before confirming. `transition.opening` shows what remains at the old folder **after** moving, including a new parent shortcut if you move up a level. `transition.destination` shows which ancestor bindings the new shortcut would hide **before** moving. Bindings are ordered outermost first. Changed choices invalidate the review. A destination already bound to another Bay or inside a non-retired legacy VM binding is refused. Folder defaults stay put. If a previous default remains at an otherwise unbound destination, review `bay default --clear -n` there, confirm it separately, then preview the move again.

`fallback_default_valid` is `null` without a nearest default, `true` for a matching registered Draft and folder identity, or `false` when Bay cannot verify that choice. Replacing the parent directory can invalidate a choice without changing the saved UUID. Preview again; you can still remove a shortcut to a missing directory. A valid choice does not override an overlapping legacy VM.

To use a stopped Draft without a folder shortcut, preview `bay remap --id demo --clear -n`. Check the old folder, remaining bindings, non-retired VM bindings and `fallback_default` for the nearest surviving folder. Then run `bay remap --id demo --clear --confirm PLAN_ID`. Use `bay open --id demo` or the library from anywhere. The UUID, project, private home, history, source and exchange permissions remain. **This does not disable Apply.** Bare `bay` in the old folder may find another Bay or offer setup. If a stale opening default blocks it, review `bay default --clear -n` in that folder separately. To add a shortcut later, remap to an unbound directory.

**Inspect `transition.startup_review` in every migration preview.** If non-null, review the indicated files and both private trees. Until approved the entire tree stays behind the old barrier. Known names are hints, not an exhaustive list of executable inputs. `inspect` includes up to eight matching nested project paths in addition to root hints. Nested names use escaped display text, not shell arguments. If `omitted_nested_inputs` is nonzero, inspect the rest of the tree too. Even an unlisted file change invalidates approval. Only after trusting that exact state, add `--approve-startup REVIEW_ID` alongside `--confirm PLAN_ID`. If unsure, leave the original in place. Removing a guest kernel or gVisor requires this additional review even when no hints were found.

**Compare before editing.** Stop the Bay and press **X** in `bay -i`
or search `:compare barriers`. In `--plain`, enter `barriers`. The
comparison reads the approved settings, even if an edit broke `bay.toml`.
It doesn't pick a target, inspect images or launch anything. For the
proposed changes as well, run `bay config explain barrier --id demo`.
`comparison.targets` starts from the **approved** settings, even when
a different proposal is pending. Compare all five providers by kernel,
resource model, required image flag, protections removed and whether to
choose a new entry. `different_image_only` means a rebuild needs a
different pin. `no_migration` means there's no same-provider switch.
`incompatible_settings` lists effective timer, detach and handoff
settings to review before moving to a VM, including inherited values.

**What needs to change before I switch?** In a bound folder run
`bay migrate check`, or use `bay migrate check --id demo` from elsewhere.
Stop first. No key, backup path or image is needed. Check `local_blockers`:

- `live_workspace`: review conversion to Draft first.
- `local_edits`: save the edited `bay.toml` separately and resolve the
  differences. Even an invalid edit is detected without interpreting it.
- `peer_channels`: disable sharing and clear channel definitions, then
  review and approve the settings.
- `saved_grants`: inspect `bay policy list` and withdraw grants, including
  expired or withheld ones. Nothing is revoked by Check.
- `recurring_upload`: inspect `bay wip status --id UUID`. Even a paused
  schedule counts. Stop the external timer and disable the reviewed
  schedule with `bay wip unschedule --id UUID --policy POLICY_UUID`.
- `managed_conflict`: a private managed file differs from its approved
  copy. After Stop, run `bay profile status --files` in a private terminal
  before deciding whether to repair it. Check does not list paths or change files.
- `profiles_unavailable`: Bay could not verify the installed profile
  lock and private copies. Resolve missing pins or unreadable files first.
  A new channel revision alone does not block migration.

The same report compares targets using approved settings. A successful
command means the inspection ran, **not** that the list is empty. An
unreadable policy or pending recovery can prevent inspection. Check does
not repair state, contact a provider, validate history or approve a
switch. Even with `local_blockers: []`, inspect the chosen target with
`bay migrate ... -n`; its checks run again against current state.

**What would a VM need?** Both private-kernel Draft targets show
`guest_budget`. The guest gets one vCPU, 768 MiB RAM and a 2 GiB volume.
The start check asks for 2,304 MiB free disk including a separate
256 MiB host reserve. Backup and temporary capture space are extra.
The host needs 1,792 MiB available memory; a limited cgroup needs
896 MiB headroom. These are overlapping checks, **not** amounts to add.
KVM and pressure checks still apply. Comparing barriers does not measure
current capacity. Process, Container and gVisor have no guest allocation
(`guest_budget: null`); host and cgroup limits still apply.

**What happens to my named entries?** Moving into a microVM or Full VM
keeps the definitions but makes them inactive. Moving back makes them
selectable again; it doesn't launch them. The comparison highlights
these changes. Each target and the reviewed `transition.named_entries`
report `configured` (count), `available_before` and `available_after`
(provider support), not preset names or commands. Check `bay entry list`
and verify the destination has the required tools before using a preset.

The common fields describe actual switches and rebuilds. Resolve local
edits and disable peer channels before converting Live to Draft.
Migration turns networking and exchange off and clears required routes.
This comparison does not check running work, grants, timers for Git uploads,
available images, host support or free space. It never selects a provider.
Use `bay migrate ... -n` with an explicit target for the actual review.

**Which protections would I lose?** Check `startup_review.removed`.
`guest_kernel` means leaving a VM for a host-kernel provider.
`userspace_kernel` means leaving gVisor for Process or Container.
`image_toolchain` means switching to host tools in Process. A move
can remove more than one. Even with no known startup files, these moves
require `--approve-startup REVIEW_ID` in addition to `--confirm PLAN_ID`.
An empty list isn't a guarantee that different images behave alike.
Use **Transitions** (`T`) or `bay migrate receipts` (`boundary.from`,
`to`, `removed`) to see which change committed. These are historical
choices, not a live inspection of the runtime.

Process uses host system tools. Container uses a verified private `/usr` with the same host kernel. This is **not** a general Docker image importer. Supply a Linux amd64 OCI layout with one uncompressed regular-file/directory layer under `usr`, including Bash, `true` and their runtime libraries. No whiteouts, device files or links. Use the manifest digest from a trusted source.

```sh
bay image add --oci "$layout" --digest "$digest"
bay migrate --id demo --barrier container --oci "$digest" --key "$lab/key" --out "$lab/before-container.bay" -n
```

Use a stopped Draft with the default shell or manual startup, no grants and no peer channels. Repeat with `--confirm PLAN_ID` instead of `-n` after review. The destination runs offline. The UUID, files and history stay together; live memory does not migrate. Return with `--barrier process`, omitting `--oci` and choosing a new backup path. A changed image or stale review is not approval.

**Moving a Bay that starts an agent or custom command?** Add `--entry shell`
for the target's default shell or `--entry none` for the manual behavior
above. Repeat the same choice on preview and confirmation. This is a saved
destination setting, unlike a one-time `bay open --entry none`. The old
startup stays active until cutover. Either override defaults to the project
root unless you specify `--cwd`, even for an inherited command. Check a
returning microVM's remembered directory separately. No agent is
launched by the migration. Review `transition.previous_entry_kind`,
`entry_override`, `entry.cwd` and `open_command.after`. With the override,
`open_command.before` is null so saved receipts don't copy private arguments.
Keep the encrypted backup and your original settings. To run the agent again,
check the target's tools and review a new `[entry]` with `bay config refresh`.
Do not assume your old flags, session ID or account access were transferred.
If a host shell would retire an unresolved agent switch, recover the
missing journal before migrating. A startup approval for a manual entry
does not authorize starting a shell. Use the matching review ID.

To rebuild a Container or gVisor Draft, use its current barrier and a different imported image digest. Review the new toolchain and startup files; changing the image requires a new review. Returning to the previous image is another migration with a separate backup. An identical provider and image is not a rebuild. Process uses host tools, so use a [reviewed tool recipe](#rebuild-a-toolchain) and cold relaunch instead. Export a separate backup before changing a recipe; recipe changes do not advance the provider generation.

For both `mode` and `migrate`, inspect `transition.previous_access`:
the old network policy, exchange permission and count of required
routes being cleared. Check `before_save` and `retention`. A null
`retention` means no extra checkpoint. Otherwise `expiring` lists
the checkpoint IDs displaced by the rolling limit; `expiring_sessions`
identifies those with encrypted conversations, if any. A separate
`byte_budget` may require additional expiry depending on the new data.
The receipt retains the **preview**, not a post-save inventory. Check
`bay checkpoint list` for what remains.
If the review won't fit the 1 MiB recovery journal with room for
publication metadata, Bay refuses before creating the backup. A large
drop in retention can produce an unusually long expiry list. Review
that change separately rather than retrying the same switch.

The archive captures the reviewed history **before** a migration checkpoint can expire older points. If the backup fails, retention is unchanged. After interruption the approved lock determines which runtime resumes. Bay preserves conflicting manual edits and refuses to guess which preferences should win.

Keep the successful `bay migrate` or `bay mode` receipt separately. Its `backup_sha256` identifies the exact encrypted rollback file, not just the workspace UUID. The preview has no digest because no backup exists yet. Bay checks the published file again before starting cutover. Do not move, modify or link it during the operation. A refusal at this final check leaves the old runtime active; a configured pre-switch checkpoint may already have been saved.

**Which changes have receipts?** Select a stopped workspace in `bay -i` and press **T** or search `:transitions`. In `--plain`, enter `transitions`. The view shows generations, operations and whether a backup digest was recorded. It omits private paths, does not check the backup and does not complete interrupted changes.

If `migrate`, `mode`, `remap` or `exchange` reports **Transition
committed but output failed**, do not repeat the change. Use the exact
`bay migrate receipts GENERATION --id UUID` command in the diagnostic
on a private terminal. This retrieves the recorded change even after a
later transition. It does not verify or restore the rollback archive.

**Lost the terminal after confirmation?** With the Bay stopped, run `bay migrate receipts --id demo`. This lists committed barrier, mode, exchange and shortcut changes newest first. Run `bay migrate receipts 3 --id demo` for the original JSON receipt for generation 3. Generation numbers can have gaps because other settings also advance the generation. A null digest means the record has no archive pin; older receipts are not retroactively verified. The list does not access keys, verify backup availability or restore anything. Full receipts can include private host paths.

**Sharing a transition with a teammate?** Run
`bay migrate receipts 3 --redacted --id demo` for one generation or
`bay migrate receipts --redacted --id demo` for the timeline. The JSON
omits workspace identifiers, names, host paths and digests. It still
reveals generation numbers, operation types, whether an archive pin
was recorded and, when known, barrier changes and access and retention
effects. Check those details before sharing. This is not a rollback
receipt. Keep the full receipt private for verification.

**What changed at the switch?** In `bay -i`, press **T** or enter
`transitions` in plain mode. The timeline shows the destination workspace
mode, previous network policy, required route count and exchange change.
A switch to Live turns off exchange but writes the original directly.
**Rolling-limit estimate** counts the points at risk from the rolling
limit before the switch, including how many held encrypted conversations.
A finite `byte_budget` could expire more points even when this count is zero.
These are not deletion receipts or a count of conversations lost.
Inspect History to see what remains. This summary excludes paths, route
names, entry arguments and checkpoint IDs. `migrate receipts` includes
the same `effects` when recorded, alongside **private** archive locations.
Older or incomplete effects are unavailable, not assumed to be zero.

For a pinned mode or barrier change, **T** and `transitions` show a
`bay migrate verify` command with the exact generation and UUID. Set
`key` and `archive` yourself in a private host shell. The console never
substitutes locations from a receipt. A broken link instead of the
receipt directory is an inspection failure, not an empty timeline.

**Moved a backup and forgot which switch it belongs to?** Stop the Bay
and run `bay migrate identify --id demo --key "$key" "$archive"`.
For both `identify` and `verify`, keep the key and archive as standalone
regular files outside the registry, original workspace and current
shortcut, including after moving the backup. Bay
authenticates that file once and looks for its exact digest in the local
receipts. It reports the matching generation and operation without paths.
No match or multiple matches means no result. It never searches your disk
or opens the recorded locations. Discovery does not establish that this
is the generation you intended to restore. Check the receipt separately.

**Is this the rollback archive for that transition?** On the trusted
host with the Bay stopped, run `bay migrate verify 3 --id demo --key "$key" "$archive"`.
Use the generation **after** the switch. Bay checks the supplied file
even if you moved it, never the path in the receipt. It checks the
authenticated workspace ID and exact encrypted bytes, not just the
key. A rename, missing digest or unrelated generation cannot authorize
the check. No restoration or interrupted-operation recovery runs.
Keep the returned `backup_sha256` separately. If the local registry
isn't trusted, use the independently saved receipt instead.

Use the **64 lowercase hex characters from the trusted receipt**, not a digest computed from the file you just received. Repeat the check on recovery: a prior verification cannot prevent a later file swap.

```sh
bay verify --key "$key" --sha256 "$backup_sha256" "$archive"
# Recover as inert files, or preview a new private Bay:
bay import --key "$key" --sha256 "$backup_sha256" --out "$new_dir" "$archive"
bay fork recovered --key "$key" --sha256 "$backup_sha256" "$archive" -n
```

Repeat the fork with the same digest and `--confirm PLAN_ID` instead of `-n`. A mismatched digest prevents publication even for another valid backup encrypted with the same key. Re-encrypting a backup changes its digest.

**gVisor** uses the same image contract, but interposes a userspace kernel on the `ptrace` platform. It is not a VM. Use `--barrier gvisor --oci "$digest"` on enrollment or migration; `--barrier process` removes that layer and no longer takes an image. No direct host network, sockets or FIFOs. There is no retry with a different platform or provider.

`bay enroll demo --empty --barrier process` explicitly selects Process for a new Draft even when global defaults specify an image. A workspace `[barrier]` with an explicit `kind` replaces the entire default provider selection, including its image. Container and gVisor enrollment require `--oci`; Process rejects it. Omitting the selection still uses defaults, and a missing default image does not trigger fallback. Use migration, not enrollment, for an existing Bay.

Use the [Linux x86-64 release 20261207.4](https://storage.googleapis.com/gvisor/releases/release/20261207.4/x86_64/gvisor.tar.zstd) with `runsc` and its sibling `gvisor-bin/` directory intact. Set `BAY_RUNSC` to the absolute executable path (default `/usr/local/bin/runsc`). Bay verifies [the five file digests and permissions](../../crates/bay-sandbox/src/gvisor/release.rs) before binding file descriptors. In the [guarded workspace command](#guarded-development-rehearsals), replace `--enrollment` with `--runsc "$BAY_RUNSC"` to exercise the dashboard, a real terminal, detached checkpoint, host restore, abrupt Draft controller loss and three-way provider round trip on synthetic files.

### Move a Draft into a microVM

For microVM and Full VM targets, compare `transition.seed_file_bytes`
with `transition.guest_volume_bytes` during `bay migrate -n`. The first
counts regular files in the project and private home, including ignored
files. Hard links count once; independent copies count separately. Sparse
holes become real bytes when imported. The second is the raw disk size,
not free space. Bay refuses a seed that fills it before starting a VM.
The sender also checks each file before staging its contents on a cold
start. Smaller seeds can still fail because of filesystem overhead, inode
limits, image contents or insufficient staging space. No automatic pruning.

`transition.guest_host_reserve_bytes` is the 256 MiB host margin, not
extra space in the guest. Allow room on the workspace filesystem for the
uncompressed stream (file bytes plus names, links and framing) **and** that
margin. At launch the VM filesystem must have the raw disk size plus the
margin free while the temporary stream still exists. On a shared filesystem
count both costs together and the margin once. Account separately for the
backup and any image import. Bay checks free space, not an exclusive
reservation: another writer can still consume it.

On Stop, allow room alongside the previous roots for both the temporary
return stream and its extracted files. Bay budgets the stream against the
same 256 MiB margin and checks for at least another stream's worth of
space before extraction. Block rounding and metadata may need more. A
failed capture does not switch to the older host copy. Free space outside
the Bay and retry `bay stop`; never remove the guest disk to make room.
Read-only directories are supported. Directories the owner cannot list
are refused: Bay needs to verify the tree and clean up incomplete copies.

With KVM, a pinned MSB runtime, Python 3.11+, curl and the musl Rust target, build and register the paired shell image from the checkout:

```sh
rustup target add x86_64-unknown-linux-musl
scripts/rust-guest-image.py --fetch
scripts/rust-guest-image.py
image=$(bay image add .build/rust-guest-image/shell.tar)
bay migrate --id demo --barrier microvm --image "$image" --key "$lab/key" --out "$lab/before-vm.bay" -n
```

Repeat with `--confirm PLAN_ID` to test the image and switch. Bay boots a disposable guest, copies both trees, shuts down, boots again and verifies the returned files before committing. Allow room for the encrypted backup, working disk and cold staging. Migrate with the default shell or manual entry, offline networking, keep on detach, no timer, handoff checkpoint or network grants. Approve [host-mediated notes](#exchange-a-note) separately after migration. The guest gets one CPU, 768 MiB and a 2 GiB disk. Only `/work/repo` and `/home/dev` return. Don't put durable data elsewhere.

```sh
bay open demo             # F6 detaches; reopen to return to the same shell
bay shell demo            # independent shell, shared writable files
bay stop demo             # cold capture, verify, checkpoint per policy
bay migrate --id demo --barrier process --key "$lab/key" --out "$lab/return.bay" -n
```

While **VM custody** is shown, the disk owns the latest files. Host Git counts and checkpoint operations must wait for Stop. Exiting a shell doesn't stop the VM. `bay emergency-stop demo` retains the disk without claiming a checkpoint. Reopen to recover saved files, not live processes or unflushed buffers. If Stop refuses a FIFO, escaping link, extended attributes or other unsupported metadata, reopen and repair it; don't delete the disk. If installation was interrupted, repeat Stop to finish both roots before opening.

Migration disables host exchange. After returning to a host Draft originally enrolled with `--allow-exchange`, review `bay exchange enable --id demo -n` and repeat with `--confirm PLAN_ID`. This checks the original folder identity without resetting the comparison base. Review Apply separately. `bay exchange disable` uses the same confirmation process.

To have `bay` enter OMP or Pi inside a **microVM Draft**, migrate with the matching paired agent image below and the default shell. Once stopped, edit the Draft’s `bay.toml` and review `bay config refresh`. For example:

```toml
[entry]
kind = "omp"
argv = ["omp", "--auto-approve"]
cwd = "project:/"
```

For Pi use `kind = "pi"` and `argv = ["pi"]`. The guest owns the conversation record in its private home. Stop quiesces the terminal before capturing that home. Detach with F6; `bay shell` opens a separate shell. Select the default shell again before migrating away. The Process entry selector and reset command do not edit guest history.

For a manual terminal use `kind = "none"` and omit `argv`. To run a command and then get a shell, use `kind = "exec"` and e.g. `argv = ["echo", "hello world"]`. On a normal cold reopen the guest remembers that it started this command, not whether it finished. Changing the entry may run it again. A guest can modify its own records: do not rely on this for exactly-once external effects.

### Full VM · Q35 on Linux

This experimental provider runs the paired Alpine system under QEMU/KVM with a private 2 GiB ext4 data disk, SeaBIOS, one CPU and 768 MiB of RAM. There is no virtual NIC, shared host directory, disk mount on the host or switch to software emulation. Only the project and private home survive cold capture. The system image is rebuilt, not a persistent package installation.

Use a trusted `qemu-system-x86_64` with Q35, seccomp and virtio support, `mkfs.ext4`, a compatible Linux kernel **with built-in** ext4, virtio PCI, block and console, and the matching `bios-256k.bin` and `linuxboot_dma.bin` together. `BAY_QEMU` overrides `/usr/bin/qemu-system-x86_64`. Set `BAY_QEMU_LIB` only for a trusted private library directory (0700). Host libraries remain part of the trusted runtime. Do not take launcher settings from project files.

```sh
python3 -I scripts/rust-guest-image.py
python3 -I scripts/rust-qemu-image.py --image .build/rust-guest-image/shell.tar \
  --kernel "$kernel" --bios "$firmware/bios-256k.bin" --out "$lab/boot"
boot_id=$(bay image add --qemu "$lab/boot")
bay migrate --id demo --barrier fullvm --image "$boot_id" \
  --key "$lab/key" --out "$lab/before-q35.bay" -n
```

Review the inventory and any startup review as above. Repeat with the required confirmations. Registration hashes the launcher, firmware, kernel and initramfs; it does not establish their provenance. Use `bay open demo` for the single shell and F6 to detach. `bay exec demo -- /bin/sh -c 'pwd; id'` runs a bounded noninteractive command (no stdin, stdout only). Use `bay stop demo` to power down, cold-read the disk, verify both trees and retire the disk. `emergency-stop` cuts power without claiming a checkpoint. Keep the boot files and matching launcher for recovery. No arbitrary OS images, passthrough devices, second shell, automatic harness or live memory transfer.

**Already attached?** Full VM has one terminal. Press F6 in the
attached terminal, then run `bay open --id UUID` in the other terminal.
This reconnects to the same guest shell. Unlike a microVM, `bay shell`
cannot create a second interactive shell on this provider.

**If startup fails:** a launcher that cannot start needs an executable
and compatible host loader. An early exit with status 127 can mean a
shared library is missing. Check `BAY_QEMU_LIB` against the trusted
installation; never point it into the project. Other early exits can
indicate unavailable KVM or unsupported devices. A timeout means the
terminal socket did not appear within eight seconds. These are separate
from a guest protocol or disk lease mismatch. Bay does not forward the
launcher’s raw stderr.

The guarded drill is `BAY_QEMU_BOOT="$lab/boot" python3 -I scripts/rust-vm.py --case qemu --bay target/release/bay`. It uses its own disposable registry and never opens `demo`.

### Independent offline VMs

For a separate VM registration rather than a UUID Draft:

```sh
bay enroll --image "$image" --network off vm-demo
```

Use a trusted runtime path without writable ancestors. `--repo ABSOLUTE_BUNDLE --commit OID` seeds an offline checkout. Default sizing is 768 MiB, one CPU and 2 GiB disk; supported disk sizes are 2, 4 and 8 GiB. This is not elastic host memory. The shell image overlays verified packages, not a general package-managed installation.

#### Start an optional native harness

For a new independent VM, `--entry shell` is the default. `none` leaves startup manual; `exec` takes an explicit argument vector and claims the command once. Use `omp` or `pi` with the matching image to let Bay select the exact native session. Do not pass `--continue` or a session selector. An idle terminal without messages is not a saved conversation.

```sh
agent=omp  # or pi
python3 -I scripts/rust-guest-image.py --agent "$agent" --fetch
python3 -I scripts/rust-guest-image.py --agent "$agent"
archive=".build/rust-guest-image/$agent.tar"
image=$(bay image add --sha256 "$(sha256sum "$archive" | cut -d' ' -f1)" "$archive")
bay enroll --image "$image" --entry "$agent" assistant
bay open assistant
# Ctrl-b then d detaches; stop from the host.
bay stop assistant
bay enroll --image "$image" --entry exec greeting -- echo 'hello world'
```

The optional builds verify [pinned downloads](../../images/rust-harness.sha256) separately from the default shell. Pi also requires `ar` at build time for its GNU runtime libraries. These guests are offline. They do not inherit host logins or authorize inference. For unrestricted manual arguments, open the shell instead.

For a stopped independent VM, `bay entry --preset shell assistant` changes the next open without booting it. Switch back with `bay entry --preset omp assistant -- --auto-approve` or `bay entry --preset pi assistant` on the matching image. The two harnesses remember their own selected UUID and last directory. Add `--resume-id UUID` before the VM name to select a particular transcript already inside the guest. An absent or ambiguous transcript blocks launch. `--cwd /work/repo/subdir` selects an existing checkout directory; the guest verifies it on open.

New guest images enforce the same version 3 session header and final newline as host-managed launches. If the guest reports **unfinished native journal record** or an unsupported version, stop the VM and preserve its disk. For example, use `bay entry --preset omp --resume-id UUID assistant` with a known complete conversation in that guest, then `bay open assistant`. Selecting the other conversation leaves the damaged file untouched. The check runs before a cold native launch, not during an active append. Updating the host CLI alone does not update an older guest.

Pass `--profile @daily` or `--profile SHA256` at enrollment to copy a [reviewed file-only profile](profiles.md) into the guest home. This resolves a channel once and records its digest. Publishing later changes does not grant them to a newly pinned VM.

For a **stopped offline VM**, export an encrypted backup, then restore as a **different** VM on a prepared host. Unlike `--out` extraction, `--as` provisions a private disk, boots to verify the paired guest, then leaves it stopped. Allow enough space for staged objects and an expanded disk. This is a fork, not a transfer of ownership.

```sh
bay export vm-demo --key "$lab/key" --out "$lab/cold.bay"
bay verify --key "$lab/key" "$lab/cold.bay"
bay import --vm --as vm-recovered --key "$lab/key" "$lab/cold.bay"
bay status vm-recovered --json
```

Use only a trusted backup and guest image. The new VM has no folder binding or inherited network grants. Dirty, staged and untracked work and private-home data can be present. An interrupted import reserves the new ID for that archive. Retry the same command, not a different archive under that ID. A completed import cannot be replayed to overwrite later work. Do not use a move archive. Run the [guarded recovery drill](../../scripts/rust-vm.py) with a paired shell image and a disposable local runtime, not a personal registry.

### Preserve a historical guest

If a stopped v1 VM predates the Rust guest protocol, use its original client to stop it. Keep that client and the matching runtime available for restore. The Rust command below backs up the **existing guest unchanged**. It does not boot it, convert it, move ownership or certify that the Rust client can run it.

```sh
bay export vm-old --preserve-guest --key "$lab/key" --out "$lab/historical.bay"
bay verify --key "$lab/key" "$lab/historical.bay"
# Restore a separate fork with the compatible reference CLI.
"$reference_bay" import --fork recovered-old --key "$lab/key" "$lab/historical.bay"
```

This single-VM operation checks the registered image digest and native cold snapshot, but treats guest contents as opaque. Restore only a trusted archive with a compatible client. Verify the recovered work before retiring anything. Never use this flag to authorize an image for execution.

### Back up a VM library

```sh
bay export --all --key "$lab/key" --out "$lab/library.bay"
bay verify --key "$lab/key" "$lab/library.bay"
bay import --vm --fork-prefix recovered- --key "$lab/key" "$lab/library.bay"
```

`--all` covers independent VM registrations, **not UUID Drafts or Live folders**. Stop the VMs first. Retired registrations are excluded. Shared images need only one archive object. Review the inventory before restoring. Every resulting name must be valid and available. Restore checks the targets before provisioning, then verifies each guest separately. On interruption, retry with the same prefix, key and archive. Do not assume that failure rolled back already verified guests.

For cross-client qualification only, add `--legacy /absolute/path/to/reference/bay --case backup` to `scripts/rust-vm.py`. The guarded drill uses a third disposable registry. It compares both clients' authenticated inventories, round-trips a two-VM library through the Go CLI, then transfers one retired Go registration back to Rust. This tests the paired Rust guest, not every historical guest image. The reference CLI is not a runtime dependency.

### Upgrade a v1 registration to a Draft

Use **only** an independent, stopped, network-off 2 GiB shell VM. No pending network replacement, workers, broker authority, profiles or selected agent conversation. An upgrade keeps the private kernel; a later `migrate` can change that choice.

```sh
bay upgrade vm-demo --as demo-draft --key "$lab/key" --out "$lab/before-upgrade.bay" -n
# Review the mapping, image, effective settings and losses before confirming.
bay upgrade vm-demo --as demo-draft --key "$lab/key" --out "$lab/before-upgrade.bay" --confirm "$plan_id"
bay plan demo-draft
```

The review maps the old name to a stable UUID and a new name. Bay verifies an independent encrypted disk backup, extracts the checkout and home by booting a disposable snapshot, tests a fresh destination guest and saves Beginning. It seals the retained image read-only, retires the old registration, then publishes the Draft. The old disk stays stopped. The new shell starts at the project root with no folder binding or inherited grants. OS changes outside the two trees remain in the backup only.

**Historical shell guests:** add `--image "$image"` to both upgrade commands to select a registered Rust shell image instead of the old system. Review both image digests. This boots a disposable copy of the old guest and runs the new image’s portable reader there as the guest developer. Only use a trusted source and destination. The source must support `bay-guest exec` and the two fixed data roots. The old system tools (including any bundled agent) are not installed in the new shell. Keep the original client for full-disk recovery.

If publication fails **after retirement**, fix the reported problem, repeat the same preview and confirm the recovery ID. Do not remove the retirement record or staging area. Before retirement the old VM remains authoritative; choose a new backup path if the previous one was already published.

A recovery preview shows `backup_sha256`. Bay pins the encrypted bytes
as written and checks the key and archive before retiring the old writer
and publishing the Draft. Confirmation after interruption authenticates
the exact backup again. A different valid backup of the same VM is not
a replacement. Restore the original bytes at the reviewed path.

For an **older interrupted retirement** without a recorded pin, add
`--backup-sha256 HEX` to preview and confirmation using an independently
kept digest of that original backup. Review the new plan ID. If the pin
is unavailable, preserve both the staged files and retired registration
for offline recovery. Do not take the digest from an uncertain replacement.
This option cannot override a recorded pin or initiate an upgrade.

### Move one offline VM instead of forking

Initialize an independent registry on the destination. Get its public ID with `bay owner` there. Verify that ID and that the original project name is free **before** retiring the source. Keep an independent backup. This requires an offline, stopped, independent VM without legacy broker authority.

```sh
# Source: permanently retire the source registration
bay move vm-demo --to "$dest_owner" --key "$key" --out "$archive"
# Destination: after transferring the archive and independently supplying the key
bay verify --key "$key" "$archive"
bay import --vm --handoff --key "$key" "$archive"
bay status vm-demo --json
```

Bay writes the source retirement record before the ownership manifest can be recovered. The source disk remains stopped. If publication fails after retirement, reissue only to the **same owner** at a new output path. Never remove the retirement record. Retry an interrupted import with the **exact** archive. The destination keeps the project ID and successor generation, not its old VM name or local binding. Bay rejects the wrong owner, a fork request, reuse of an occupied ID and replay after completion. Do not clone registry owner markers or start retained VMs directly. This coordinates two trusted operators; it is not a distributed lock.

## Run a data-only task

Use the optional [Wasmtime worker](../../tools/bay-wasm/) with a stopped workspace. Install the trusted helper at `$BAY_HOME/helpers/bay-wasm` (directory 0700, executable 0500). Compare the engine and module hashes against independently approved pins before running.

```sh
printf '%s' 'explicit input' | bay task --id demo task-v1 count.wasm \
  --module-sha256 "$module_pin" --engine-sha256 "$engine_pin"
```

`task-v1` returns a signed integer; `transform-v1` returns UTF-8 text. Both use at most 64 KiB of input or output. Only one helper call runs per registry. The request digest covers the workspace, approved revision, operator, operation, pins and input. The result is untrusted JSON data, never an instruction. This operator invocation does not give an agent a controller socket, service grant or workspace mount.

## Exchange a note

Two stopped local Drafts can opt into reciprocal channels in their approved configs, even across barriers. For example, send a build result from a stopped microVM Draft to a Process Draft. Both commands run on the host. No guest network access, shared folder or agent permission is added. A VM awaiting cold recovery is not stopped for this purpose. Remove the channels and approve that change before switching barriers.

Use the other UUID on each side. Set both directions below to `out` on the sender and `in` on the receiver. `none` denies and `both` permits either direction subject to the other endpoint.

**What does `none` turn off?** Only the peer channel. Check
`approved_network` separately: it describes policy, not working routes
or direct Internet access. `original_access` is `live` for immediate
host edits, `reviewed_exchange` for a Draft with Apply and Absorb, and
`none` for neither. Two Drafts can exchange work through a shared
Original even with peer channels off. This review does not check for
other writers. A seed or folder binding alone is not ongoing access.

**What would this policy edit open?** Before approving, compare
`peer_policy.active` and `peer_policy.candidate` in `bay config explain --sources`.
`bay config refresh -n` also prints the comparison when peer settings change.
Each side counts channels after applying its own ceiling and `local_only`.
A `both` channel can count once in each direction. `blocked` counts rows
with neither direction; `device_status` and `bridges` count rows still
permitted locally. Changing only the ceiling can enable old rows without
editing any. `edited` includes changes to limits, paths and pins even if
counts stay equal. Renaming a channel or changing its peer removes one
row and adds another. Check the actual rules in private `bay.toml`.

These counts describe one side, not permission to send or receive. They
do not check pauses, the other Bay, directory custody or queued exchanges.
On Live, check `live_policy` separately on each side. `disabled` means no
incoming channels. `incompatible` means the **entire** endpoint is blocked,
even if some rows count as inbound. `add_only` allows reviewed additions;
`create_replace_delete` means at least one channel also allows reviewed
replacement or deletion. Acceptance writes to the original host folder.
After approval, use `bay peer channels` to check reciprocal local policy.

**Keep peer exchanges on this host.** Add `local_only = true` inside
`[peers]` before the first `[[peers.channels]]` and approve the change.
To keep the agent offline as well, set `[network]` separately:

```toml
[network]
mode = "off"
required = []

[peers]
direction = "both"
local_only = true
```

Neither direction grants access by itself. Add reviewed local channels
as below. This ceiling disables signed device status (including manual
JSON exchange), direct PINC routes and PINC/Vera note bridges. Bay never
downgrades a bridged note to plain delivery. Ordinary reciprocal local
exchanges still require both approvals. `bay peer channels` marks
blocked rows `disabled`; **o** in `bay -i` shows the restriction.

The ceiling defaults to false; pairing still requires explicit channels.
Removing the ceiling can enable previously configured rows on approval,
so review the entire list. To migrate, switch modes, quarantine or
clear a pause, remove all rows and set `direction = "none"`. You may
keep `local_only = true`. This setting does not block other host tools,
copying files by hand or forwarding by a recipient.

**Check the agreement without opening messages.** Run `bay peer channels --id "$sender"` for JSON. In `bay -i` press **o** or search **Peer channels**. In plain mode enter `channels`. The direction is relative to the selected Bay. `declared` is the channel rule; `local` also applies the local ceiling. For matching stopped local endpoints, `direction` includes the other side's restrictions and the smaller byte and lifetime limits apply. Limits count the encoded payload, not the decoded file size. `no_match` means incompatible rules; `unavailable` means Bay cannot check the other registration. Check both approvals and stopped states. `remote_unchecked` shows only the local rule for signed device status. This snapshot never opens the inbox, contacts a device, runs helpers or grants access. Release and receipt still check current consent separately.

**Will it fit?** A matched policy can still be too small for any message.
`capacity.minimum_encoded_bytes` includes the wrapper.
`capacity.max_content_bytes` is `null` when even that minimum is too
large. Zero means an empty file fits. For `files.v1` the limit accounts
for hex encoding. For `checkpoint-ref.v1` it describes the saved file,
not the fingerprint. For notes it counts UTF-8 bytes of text or transform
**output** without JSON escaping. Quotes, backslashes and control characters
consume extra space. Bay doesn't inspect saved files, open messages or
run transforms for this estimate. Queue limits and review still apply.

```toml
[peers]
direction = "out"
[[peers.channels]]
peer = "7fe52cde-0919-45e6-9220-3c1c38a7d122"
channel = "build"
direction = "out"
type = "note.v1"
max_bytes = 1024
ttl_seconds = 600
review = "each"
```

```sh
printf 'Build passed' | bay peer --id "$sender" note "$receiver" build
bay peer --id "$sender" release "$receiver" "$exchange" --confirm "$sender_plan"
bay peer --id "$receiver" receive "$sender" "$exchange" -n
bay peer --id "$receiver" receive "$sender" "$exchange" --confirm "$receiver_plan"
```

The first review produces an exchange ID and release plan. The receiver independently reviews the staged note. Receipt does not write a project file or execute text. The default is local custody with no external service.

### Ask for backup or profile review without sharing details

Use a separate local `review = "each"` channel for each question. In
the Git example below, substitute `channel = "backup"` and
`type = "recovery-review.v1"` on both endpoints. For profile drift,
use `channel = "settings"` and `type = "profile-review.v1"`. A Git
channel cannot carry either flag. These channels grant no access to
files, profile revisions, backup locations or the catalog.

```sh
bay observe --id "$sender" --recovery --profiles --policy
bay peer --id "$sender" recovery-review "$receiver" backup
bay peer --id "$sender" profile-review "$receiver" settings
```

Each command prepares a separate private offer. Review, release and
receive each as below. The same 60-second preparation window and optional
`--defra` check apply. Both answers describe the sampled moment only:

- **Recovery:** `needs_review` is true unless a recorded export matches
  the settings generation and checkpoint index. Even false does not
  verify the backup media or account for unsaved files.
- **Profiles:** true if a tracked profile changed or was unavailable.
  False includes a workspace with no tracked profiles. No update is
  requested or approved by either answer.

A missing sample cannot produce a flag. An unavailable export recorded
in a recovery sample **does** need review.

### Share a Git review flag without sharing the journal

To tell one local Draft that another needed a Git review, add this row
to the sender’s approved outbound channels. On the receiver, use the
sender’s UUID and `direction = "in"`. Enable the corresponding ceilings,
keep `local_only = true` and approve both revisions.

```toml
[[peers.channels]]
peer = "7fe52cde-0919-45e6-9220-3c1c38a7d122"
channel = "check"
direction = "out"
type = "git-review.v1"
review = "each"
max_bytes = 128
ttl_seconds = 300
```

```sh
bay observe --id "$sender" --git --policy
bay peer --id "$sender" git-review "$receiver" check
# Read needs_review in the private offer. Use its exchange_id and plan_id.
bay peer --id "$sender" release "$receiver" "$exchange" --confirm "$release_plan"
bay peer --id "$receiver" receive "$sender" "$exchange" -n
bay peer --id "$receiver" receive "$sender" "$exchange" --confirm "$receive_plan"
```

`needs_review: true` means dirty paths, commits ahead or behind, or
no reliable upstream comparison. `false` means clean and even with the
**local** upstream ref at observation, not necessarily pushed. No fetch.
Missing Git data, a failed probe and a non-repository cannot produce an
offer. Nothing accepts a caller-supplied result.

Bay checks the sender’s last signed observation in the journal prefix
it reads. Both samples must be in that event, under the current approved
lock. Prepare within 60 seconds (deadline rounded down to whole seconds).
A newer plain observation for that Bay requires a new sample. Add `--defra`
to `git-review` to require a matching private workspace projection as well;
it does not publish the observation or give the recipient database access.

Only the flag and ordinary exchange metadata cross the channel. Git
counts, references, lock fingerprint, journal position and sample time
stay private. The offer is historical once prepared: later edits or
observations do not update it. Cancel rather than release an obsolete
result. The channel TTL and approvals still apply. This isn't a live
monitor, independent attestation, or authorization to publish work.

### Return a Trial verdict

A stopped microVM sends a note to a Process Draft. To let the Draft report a check back without allowing a text reply, set both ceilings to `both` but leave the original note rows one-way. Before creating the Trial, add this separate row on the Process side. On the VM side use the Process UUID and `direction = "in"`. Review and activate both configurations.

```toml
[[peers.channels]]
peer = "7fe52cde-0919-45e6-9220-3c1c38a7d122"
channel = "result"
direction = "out"
type = "trial-verdict.v1"
max_bytes = 128
ttl_seconds = 300
review = "each"
```

```sh
bay trial receipt "$trial" "$operation"
bay peer --id "$process" verdict "$vm" result "$trial" "$operation"
# Use the new exchange and plan from the private preview, not the original note.
bay peer --id "$process" release "$vm" "$exchange" --confirm "$release_plan"
bay peer --id "$vm" receive "$process" "$exchange" -n
bay peer --id "$vm" receive "$process" "$exchange" --confirm "$receive_plan"
```

Bay reads the stopped Trial's host receipt. A normal exit maps to `passed` (zero) or `failed` (nonzero); confirmed cancellation maps to `cancelled`. Incomplete, timed-out, signal-only, truncated or mismatched results don't qualify. The exchange UUID identifies the report. No Trial or operation ID, command, exit number, output, file or path goes with it. This reports an exit, **not** which check ran or whether code is correct. A sender can choose which result to offer.

Create the offer under the original parent policy before Trial expiry (rounded down to whole seconds), promotion or discard. Once sealed it's a historical report: closing the Trial doesn't recall it. Use `peer cancel` to withdraw. Release and receipt still require current approvals, channel lifetime and separate reviews. This is a local Draft exchange, not an automatic device `status.v1` route, an agent callback or permission to start a guest.

### Inspect or cancel local offers

**Before changing settings:** pending offers and device status are
bound to the approved generation, not just the Bay UUID. Even changing
the rolling checkpoint count, adopting a profile or renaming a Bay
can invalidate offers, requests, cached answers and status receipts.
Finish important exchanges first. A same-name rename does not advance
the generation. Look for `peer_impact` in rename, retention, remap and
exchange setting previews. The warning describes the active peer policy,
not whether another person has an offer for you. It does not inspect
the journal, contact a device or recall anything already delivered.

```sh
bay peer --id "$receiver" pending
bay peer --id "$sender" list "$receiver"
bay peer --id "$sender" list "$receiver" --exchange "$exchange"
bay peer --id "$receiver" list "$sender"
bay peer --id "$receiver" list "$sender" --pending
bay peer --id "$sender" cancel "$receiver" "$exchange" -n
bay peer --id "$sender" cancel "$receiver" "$exchange"
```

A sender sees `staged` as a historical receipt, not a live inbox status. Check `expires_at` separately. Neither expiry nor a policy change reveals whether the receiver acted. Cancel closes any remaining local offer. For a staged exchange, `cancelled` acknowledges the sender's request even if the recipient already acted. It cannot recall bytes, reverse an import or overwrite the recipient's decision.

**Review before closing.** Use `cancel` as sender or `reject` as
recipient with `-n` (`--dry-run`). Check the two UUIDs, exchange, channel,
deadline and effect. `state` is your current view, **not** the outcome.
Neither preview opens the payload, approves anything or reveals the
recipient’s decision to the sender. `close_review` is for that one
Cancel or Reject only, never Release, Receive or file acceptance.
Like `list`, it can expire or revoke offers. An expired preview is
withheld. To act immediately, repeat without the flag. Cancel can also
close a staged receipt after expiry; it is not proof of recall.

```sh
bay peer --id "$receiver" reject "$sender" "$exchange" --dry-run
```

**Local offer limits.** Each endpoint allows 32 reservations and 256 KiB
of encoded offers in total, counting both directions. A staged offer
keeps its reservation until its deadline or sender cancellation, even
after a private decision. The reservation does not keep the payload key
alive. This keeps new offer admission from reporting a recipient’s choice.
Each endpoint also allows eight new offers per rolling minute. Cancellation
does not refund that rate limit. The registry holds up to 2,048 offers
including replay records retained for two hours from creation.

**Lost the reply?** Use the `--exchange` command on stderr rather than
creating another offer or repeating the decision. It returns one visible
metadata row or `[]` for an unknown or invisible exchange. It has the same
expiry and revocation effects as `list`. No note text, file contents or
approval code is returned. A private offer has not been released.
Review it with `release ... -n` before deciding whether to send it.

**If the terminal itself might disappear**, generate and save a random
UUIDv4 on the sender before creating the offer. Append `--request UUID`
to `note`, `file`, `reference`, `change`, `transform`, `verdict`,
`git-review`, `recovery-review` or `profile-review`. Put the request
last, after `--diff` or `--defra` if used.
Even if both output streams are lost, the sender can recover the
exchange number without submitting the content again:

```sh
request=$(uuidgen --random)
printf '%s\n' "$request"     # retain this privately before continuing
printf 'Build passed' | bay peer --id "$sender" note "$receiver" build --request "$request"
bay peer --id "$sender" list "$receiver" --request "$request"
```

The request ID stays local. The returned exchange ID, not the request,
identifies the offer for release or cancellation. A duplicate request
from the same sender is refused even for different content or a
different recipient while the record is retained. Lookup only matches
the original sender and recipient in that order. A recipient cannot use
it to learn about a private offer. `[]` is not proof nothing happened:
check both IDs and the two-hour journal retention window. Never recycle
IDs or automatically retry after that window. A staged receipt is not
a read notification.

Use `list` to recover a transformed note or Trial verdict even after
removing the module or discarding the Trial. It doesn't rerun anything
or display the result. Creating an offer again can run the transform
or inspect the Trial **before** Bay checks for a duplicate. The request
prevents a duplicate offer, not repeated computation. Upgrade all
controllers before using this field; older readers can refuse the journal.

**What needs my review?** `list OTHER_UUID --pending` shows your unreleased offers and the other Bay's staged offers awaiting your decision, earliest deadline first. An unreleased offer stays invisible to its recipient. Once released it leaves the sender's queue regardless of the receiver's decision. Like `list`, this can retire expired or revoked offers. It does not open payloads, display file paths or grant approval. Use `release`, `receive` or `accept-file` with `-n` to review one exchange. After an interrupted file import, check checkpoint receipts first: pending journal settlement does not mean the file is absent.

**Across local peers:** `bay peer pending --id UUID` orders incoming and outgoing reviews together by expiry. Check `unavailable` first: a listed UUID means the queue is incomplete. Stop busy peers, review approvals and retry. Bay doesn’t scan unrelated Bays, contact devices, show unreleased incoming offers or open note and file contents.

Unlike `peer channels`, this settles custody. Lock contention alone skips a peer. Once Bay holds the lock, an invalid approval or outstanding guest custody revokes that endpoint’s pending offers, **including offers with other Bays**, just like pairwise review. Expiry applies even when every peer is busy. A changed or invalid endpoint can also invalidate its device status requests and erase cached answers and receipts, including those with other devices. If a deadline passes during review, refresh before acting.

In `bay -i`, **o** inspects policies only. For a stopped Bay, use **O** or **:peer queue** and read the consequences before pressing **Y**. Only then does Bay run the local pending check. The screen lists unavailable peers first, then directions, exchange IDs and UTC deadlines. An incomplete queue is not an all-clear.

Each offer shows a **Private preview** command with the selected Bay's `--id`, the other Bay and the exchange ID. For incoming files, the queue distinguishes a private Draft from a Live host write. For Live changes it warns about possible replacement or deletion based on the channel, **not** by opening the payload. Run the preview separately in a private host terminal under the same registry to see the exact operation. The final `-n` asks for review without approval; unlike the queue, this can display sensitive content. Checking the queue never releases or accepts an offer. The plain console remains read-only: use the explicit CLI command for this check.

**Compare a checkpoint reference.** For an incoming `checkpoint-ref.v1`,
press **r**, enter the offer number, then enter a local checkpoint ID
or `origin` for the current Beginning. Check the sender, channel and
exchange, then press **Y**. The result compares the agreed file's saved
bytes, not the working tree or entire project. An unavailable file or
offer is **not** a mismatch. No filename, digest or contents are shown.
The comparison sends no reply and does not consume the offer. Expiry
and revocation still apply. Use the separate CLI preview for receipt.

**Review a local message.** In a full-size queue press **r** and enter
the offer number. Check **From** or **To**, exchange and channel before
pressing **Y** to show the content. Notes are escaped and every data line
starts with `|`. Treat it as untrusted text. Esc leaves the message
unconsumed; for **incoming** offers a separate **Y** on the final page records receipt and
removes it from the queue. The sender still sees only staging. Terminal
recordings may retain a preview. No file is written into a workspace.

**Outgoing:** verify the recipient and the exact content. Only **S** on
the last Release page stages it for that peer. **Y** there cancels.
Staging is disclosure, not proof of receipt. Cancellation cannot recall
bytes already delivered. If the result is unclear, inspect `bay peer
list OTHER_UUID --id UUID --exchange EXCHANGE_ID` before doing anything
else. If the sender requires a settings signature, use the separate
host CLI preview and signed confirmation instead.

This works for local notes, Trial verdicts and Git, backup or profile
review signals. Use the displayed host command for bridged notes, file
changes and checkpoint references. Reading never starts a bridge.

**Want to decline without seeing the contents?** From a nonempty peer
queue press **D**. This switches the same snapshot to Cancel previews
for your private offers and Reject previews for incoming staged offers.
It does not contact peers or close anything. Copy the command to your
host terminal with `-n` **before** the IDs so an incomplete copy cannot
turn into a decision.

```sh
bay peer --id "$sender" cancel -n "$receiver" "$exchange"
bay peer --id "$receiver" reject -n "$sender" "$exchange"
```

To finish inside the console, press **x** in Cancel / Reject previews
and enter the offer number from that snapshot. Verify the Bay, peer,
exchange ID, channel and deadline. Press uppercase **Y** separately to
close only that offer. Esc cancels. A private offer that has since been
released can't be cancelled through the old queue. Check the exchange on
the host if the result is uncertain. No message or file is opened.

The host rechecks the offer and may retire expired or revoked custody.
Omitting `-n` closes an eligible offer immediately. It cannot recall a
previous preview or undo an import. Reject does not notify the sender.

To close **only what you reviewed**, use the `close_review` from the
corresponding `-n` result. Place `--confirm` before the IDs so a truncated
command cannot become an immediate decision.

```sh
bay peer --id "$sender" cancel --confirm "$cancel_review" "$receiver" "$exchange"
bay peer --id "$receiver" reject --confirm "$reject_review" "$sender" "$exchange"
```

Choose one action. Releasing a private offer invalidates its earlier
Cancel review. Changing either approval, passing the deadline or closing
the offer invalidates a reviewed decision. A staged Cancel review does
not reveal whether the recipient has acted. It cannot recall their copy.
An interrupted reply is not a reason to repeat: inspect `peer list
OTHER_UUID --exchange EXCHANGE_ID` from the acting Bay. This listing
does not include review codes.

### Pause all peer communication for one Bay

On the trusted host, stop the selected Bay first. Run
`bay peer pause --id UUID` to block new local offers, imports, transforms
and device status exchanges in both directions. No confirmation or
contact with another device is needed. This also retires this endpoint's
outstanding offers, requests and cached answers in the local journal.
It **cannot recall** a released message or stop bytes already in flight.
It does not stop an agent, revoke Internet routes or change the other
device's policy. Don't use an older controller that ignores the pause.

`bay peer pause-status --id UUID` checks the local block only.
In `bay -i`, press **o** or enter `channels` in the plain console for
the local pause notice. **O** skips the queue when paused. Reading the
notice does not open the journal. To verify retirement explicitly,
press **v** in the paused channel view or type `channels verify` in
plain mode. These run the same local check as `pause-status --verify`.
A missing journal is not a verified retirement. If busy,
finish the conflicting operation and retry; don't assume a pause was
installed. If output was lost or journal cleanup failed, check the
marker with `pause-status`, repair storage if needed and repeat `pause`.
Do not remove files manually.

**Did local retirement finish?** Run `bay peer pause-status --verify --id UUID`
while stopped. This requires a pause bound to this owner and UUID.
`journal: "retired"` means the current authenticated journal contains no
retained offer keys, outstanding device requests or cached answers for
that Bay. `absent` means there is no local journal to inspect; it is
not evidence of previous cleanup. A missing or damaged pause, contention,
unreadable journal or remaining custody fails the check. Unlike repeating
Pause, this reads without retiring offers, removing files or contacting
a peer. It cannot verify remote deletion or find old backups.

**Trusted displays:** launch `bay adapter peer-pause UUID`, require
`peer_pause_v1` and call `client.peer_pause(&owner, uuid, generation)`.
The fresh local observation returns `not_paused`, `paused_without_journal`
or `retired_locally`. Only the last verifies local retirement. A missing
pause never means a channel is authorized. Treat busy, stale, damaged
or expired results as unknown. This pipe cannot change the pause,
inspect messages, name a correspondent or contact another device.

To start over, remove the channel entries and set `[peers]` to
`direction = "none"` in private preferences. Review and confirm
`bay config refresh --id UUID -n` with the usual separate `--confirm`
step. Then run `bay peer unpause --id UUID`. Clearing the block records
the disabled revision, even if this creates the first peer journal.
It cannot restore old permissions or messages. Review any new channels
separately at both ends.

### Compare a checkpoint file without sending it

Use `checkpoint-ref.v1` between two stopped local Drafts. Both operators
approve the same channel and exact `share/NAME` path. This is an
alternative to `files.v1`, not permission to request its contents.
Use the other UUID, `in` on the receiving side and `out` on the sender:

```toml
[peers]
direction = "out"
[[peers.channels]]
peer = "7fe52cde-0919-45e6-9220-3c1c38a7d122"
channel = "compare"
direction = "out"
type = "checkpoint-ref.v1"
path = "share/result.txt"
max_bytes = 256
ttl_seconds = 600
review = "each"
```

```sh
bay peer --id "$sender" reference "$receiver" compare "$checkpoint"
bay peer --id "$sender" release "$receiver" "$exchange" --confirm "$release_plan"
bay peer --id "$receiver" compare "$sender" "$exchange" "$local_checkpoint"
bay peer --id "$receiver" receive "$sender" "$exchange" -n
bay peer --id "$receiver" receive "$sender" "$exchange" --confirm "$receive_plan"
```

**Compare** is optional. Use a retained ID from `bay checkpoint list`
in the receiving Bay while the offer is staged, not `latest`.
`matches` compares the saved bytes at the
agreed path, not the current checkout, permissions or other files.
A missing or invalid selection is an error, not a mismatch. The answer
stays local, reveals neither fingerprint and does not consume the offer.
As with other peer reviews, expiry or changed grants can retire offers.

**Receive** shows `file_bytes` and `file_sha256` for private review before
confirmation. `bytes` counts the encoded projection, not file size.
The controller reads one independent saved project file (up to 32 KiB),
not the current tree. The offer contains only its length and SHA-256.
The exchange ID does not grant access to the checkpoint. No file is
installed, no checkpoint is created and `accept-file` is refused.
A digest can identify known or guessable content. Never use this channel
for secrets. The comparison does not establish who authored the file.

### Review a change between two saved Drafts

If the receiver saves before `peer-accept` and cannot include its
conversation, Bay records the omission on the checkpoint. A warning
can arrive **after** the file or change has been accepted. Check
`bay checkpoint receipts --exchange EXCHANGE_UUID` on the receiver
before retrying. A one-way sender still sees `staged`, not the
receiver's decision.

For a Live recipient, a new file or change cannot be accepted at or
under `.git`, even on an older registration. Use a normal worktree.
Keep both the original and Bay storage quiet through confirmation.
A change to either tree during review can interrupt acceptance. If
recovery reports unexpected files, preserve both trees for review.

Use `change-set.v1` only when a recipient may need to **replace or
delete** data. For additions alone use `files.v1`. Configure this
channel on both stopped Bays and approve it separately. The sender
must be a Draft. Reverse the UUID and use `in` on the receiver. Both
sides must name the same exact path. The example sends to a Draft.

```toml
[peers]
direction = "out"
[[peers.channels]]
peer = "7fe52cde-0919-45e6-9220-3c1c38a7d122"
channel = "report"
direction = "out"
type = "change-set.v1"
path = "share/report"
max_bytes = 65536
ttl_seconds = 300
review = "each"
```

```sh
bay peer --id "$sender" change "$receiver" report "$from" "$to" --diff
# Review the action, path, expected digest or absence, and proposed bytes.
bay peer --id "$sender" release "$receiver" "$exchange" --confirm "$release_plan"
bay peer --id "$receiver" accept-change "$sender" "$exchange" -n
# Check the local preimage, proposed result, save impact and any deletion.
bay peer --id "$receiver" accept-change "$sender" "$exchange" --confirm "$accept_plan"
```

`from` and `to` are retained workspace checkpoint IDs in the **sender**.
Each must contain a real `share` directory. A missing file in `from`
means create; a missing file in `to` means delete. Empty bytes are
data, not deletion. Identical content, two absences, unreadable files,
case aliases, links, executable files and directories are refused.
Each input is at most 32 KiB. Check `peer channels` → `capacity.changes`
for separate create and replace limits and `delete_fits`. For changes,
`max_content_bytes` is the creation ceiling; `null` can still permit
deletion because deletion has no new content. The outgoing
offer includes the previous digest when present, **not** the old bytes.
Digests can disclose guessable data.

In a private host terminal, append **`--diff`** when preparing the
offer to see `local_diff` between the two saved sender versions. This
can show text that was removed. It creates a pending offer, not a
delivery. Neither this comparison nor old bytes are included in the
payload, receipts or later `release -n` preview. Omit the flag when
capturing output for automation.

Review privately. The recipient preview includes an escaped `diff` of
the local file against the proposed result. It shows one changed span,
not a patch. Truncation is marked; binary or non-UTF-8 content has no
text comparison. Check `old_hex` and `new_hex` for exact bytes. Absent
sides have no hex field, unlike an empty file. The diff isn't sent to
the other Bay or saved in a receipt. A replacement or deletion needs an exact match
to the old SHA-256. A create requires absence. New bytes get mode `0600`.
If the destination diverges, reject the offer and agree on a fresh base;
there is no forced overwrite. An unrelated Draft edit invalidates approval.
`receive`, `compare` and `accept-file` cannot authorize this operation.

**Accept directly into a Live original.** Only on the receiving offline
Process Bay, add `allow_live_changes = true` inside the specific
`[[peers.channels]]` block for `change-set.v1`. Set both direction
fields to `in` and use `review = "each"`. Approve the settings locally
and check `bay peer channels`. A Draft grant alone cannot enable Live
changes. Do not set this flag on the sender, on Drafts or for `files.v1`.

Stop external writers before previewing. In `accept-change -n`, check
`review.host.root`, `destination`, `modified` and `removed` against the
operation and exact bytes. Confirmation swaps the **whole original
directory** immediately, even for a single deletion. Reopen the folder.
There is no Apply step. Keep the Undo receipt. A stale host tree or
different enrolled directory invalidates the review.

The pre-accept checkpoint policy and Undo procedure below apply. No
automatic Apply, reply, script or Git operation. Only one path per offer;
do not use separate approvals to simulate an atomic rename.

### Offer a saved file to another Draft

For both `accept-file -n` and `accept-change -n`, check
`review.automation_warning`. For example, `share/Makefile` can change
what a build does even when the file isn't executable. The recipient's
review includes this warning for known names, including on removal.
Review other files too: the name alone can't tell what your tools read.
Stop watchers before confirming. An older uncommitted approval without
a newly required warning needs a fresh preview. If delivery was
interrupted, check the existing receipt before taking any further action.

Bay rechecks the destination inventory during final peer approval
in both Live and Draft. If a racing edit leaves conflicting trees,
preserve the workspace and `history/restore-stage` for recovery.
This check is not an exclusive lock on outside editors. Stop them
before accepting a Live offer and keep them stopped through completion.

A stopped Process **Live** Bay can also receive a file. In that case the recipient's `share` directory is on the host. Use `direction = "in"` on the receiver's `[peers]` and on **every** channel. Use `files.v1` with `review = "each"` for additions. Replacement and deletion require the separate Live change permission above. A Live Bay cannot send, receive notes or use device status.

Both stopped local Bays must approve the **same** exact `share/NAME` path on a `files.v1` channel. Use the other UUID on each side, `out` on the Draft sender and `in` on the recipient. Create the real `share` directory in each project first. Only the sender should have the named file. Save a checkpoint there before preparing the offer.

```toml
[peers]
direction = "out"
[[peers.channels]]
peer = "7fe52cde-0919-45e6-9220-3c1c38a7d122"
channel = "report"
direction = "out"
type = "files.v1"
path = "share/result.txt"
max_bytes = 16384
ttl_seconds = 600
review = "each"
```

```sh
bay peer --id "$sender" file "$receiver" report "$checkpoint"
bay peer --id "$sender" release "$receiver" "$exchange" --confirm "$release_plan"
bay peer --id "$receiver" accept-file "$sender" "$exchange" -n
bay peer --id "$receiver" accept-file "$sender" "$exchange" --confirm "$accept_plan"
```

Review the exact hex bytes and path before release. The encoded payload, including two hex characters per byte, must fit both channel ceilings. The selected file comes from the saved project, **not** later edits, the paired host tree or the private home. Bay rejects links, directories and hidden names. A permitted file can still contain secrets. Release stages one sealed offer; it never edits the other project.

The receiving operator reviews the current tree, content hash, exact bytes and checkpoint impact. A channel approval or release is **not** consent to write. To decline, run `bay peer --id "$receiver" reject "$sender" "$exchange"` instead of confirming. Acceptance adds a new `0600` file only. A case collision, changed tree, expired offer or stale policy stops the transfer. No automatic execution, reply or PINC forwarding.

- **Draft:** the addition stays private until a separate Apply.
- **Live:** stop external writers first. Check `review.host.root`, `destination`, the tree identity and the empty removal and modification lists. Confirmation replaces the whole original directory immediately, as with Restore. Reopen it afterwards. There is no separate Apply. A directory lock coordinates Bay operations, not editors that ignore locks.

The `peer-accept` checkpoint trigger applies if enabled. Acceptance never advances protection. Keep the returned `undo_receipt` and preview `bay restore --id "$receiver" --undo "$undo_receipt" -n`. If interrupted, keep both trees intact, finish stopped-workspace recovery and inspect `bay checkpoint receipts --id "$receiver"` before retrying. A committed receipt prevents a second import even after Undo. Later edits block Undo rather than being overwritten.

If either `peer-accept` or `restore` needs an automatic checkpoint,
Bay verifies protected file objects before accepting. For example,
with `before_write = ["restore"]`, acceptance makes no extra checkpoint,
but a missing Beginning object could otherwise prevent Undo immediately.
This check is not a reservation of future free space.

`undo_preview` gives the exact command for the receiving Bay. A prior
receipt is evidence of an earlier write, not proof that the file is
still present. If output fails after acknowledgment, use the command on
stderr instead of accepting again. If a retained manifest needed for
cleanup is missing, recover it before attempting a new import.

**Lost the acceptance result?** On the stopped receiver, use the offer's
full `exchange_id`, not the sender UUID or plan digest:

```sh
bay checkpoint receipts --id "$receiver" --exchange "$exchange_id"
```

This checks the receiver's own restore history without contacting the
sender or opening the inbox. It works after expiry or policy withdrawal.
An empty array means no matching import receipt in **this** history,
not permission to retry. Omit `--exchange` to see all restore receipts.
A match survives Undo; it does not prove the file is still in place.
Use its `id` for `bay restore --undo RECEIPT -n` to check current applicability.
If the import committed but the inbox update or cleanup failed, Bay
prints the lookup command on stderr. Check `peer list` before retrying:
cleanup can fail **after** acknowledgment. “Prior import receipt found”
means this attempt did not write the file, even if acknowledgment is due.

If the offer is still valid, preview `accept-file` or `accept-change`
again. When `already_committed` is true, compare `undo_receipt` with
the recovered ID. Confirmation acknowledges the existing import without
writing again. Otherwise review the preview as a **new write**. Do not
delete the recovery directory or run an old confirmation blindly.
Sealing protects the offer in transit between local Bays, **not** the
imported file, workspace history or recovery stage.

### Transform a note before review

To share just a projection, install the [data-only worker](#run-a-data-only-task). Append the following subtable to **both** matching `note.v1` channel definitions. Replace the example values with independently verified SHA-256 pins. Review and approve both configs.

```toml
[peers.channels.transform]
module_sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
engine_sha256 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
```

```sh
bay peer --id "$sender" transform "$receiver" build ./summary.wasm < report.txt
```

Only the host operator selects the module file. Bay checks both pins before running `transform-v1` on up to 64 KiB of explicit UTF-8. It checks both approvals again, applies the tighter channel limit to the encoded note and shows the escaped result before release. The worker does not get the workspace. The raw `note` command is disabled for this channel. A missing helper, failed transform, empty result or mismatched pin never sends the original as a fallback.

Inspect the entire result: a module can echo its input. Use the same **release** and **receive** reviews as above. Neither review reruns the worker. Cancelling a pending projection affects only the note, not the input file.

Instead of receiving, the recipient can run `bay peer --id "$receiver" reject "$sender" "$exchange"` without opening the note. Rejection discards the sealed note and invalidates pending Receive approvals. Only the recipient sees `rejected`; the sender's list still shows `staged`, just as after acceptance. Neither Reject nor Cancel recalls a previously displayed preview. Upgrade every controller before using these operations. Earlier readers that do not recognize `rejected` or `cancellation_requested` cannot read a journal containing those records.

## Pair two stopped Drafts for Git status

A `status.v1` channel shares exactly **clean**, **dirty** or **unknown** about the current Git worktree. Clean does not mean pushed. Missing Git metadata or an unavailable probe means unknown. The signed messages include routing, timestamps and public identities, not paths, remotes, filenames or note text. They are **not encrypted**. Carry them over a private, authenticated channel. Nothing listens on a network port.

1. Run `bay peer identity --id NAME` separately on each host. This creates or reopens a workspace signing key in the private peer journal. Compare the two UUIDs and full public keys over a trusted independent channel. A restored fork gets a new identity; never copy a registry to keep a pairing.
2. On the sender, use the recipient's UUID and `peer_key` in the local `bay.toml` below. On the recipient, use the sender's values and change **both** directions to `in`. Merge into existing `[peers]` settings. `automatic` allows only this closed status type, never notes or files. The local operator still invokes each step.
3. On each host, inspect `bay config refresh --id NAME -n` and approve the correct review ID with `bay config refresh --id NAME --confirm REVIEW_ID`. Keep both clocks synchronized.

With [settings signatures](#require-a-separate-settings-signature), each
host's approver signs its own `adopt` challenge. Verify the full peer
UUID and public key in the **Proposed** section before signing. The
operator key approves local policy; the workspace key authenticates the
status packet. Changing the proposed peer key while waiting for a signature
invalidates approval. If you lose the signer, `bay peer pause --id NAME`
still blocks new exchanges and cached replies. Unpausing cannot reactivate
the old channels.

```toml
[peers]
direction = "out"
[[peers.channels]]
peer = "7fe52cde-0919-45e6-9220-3c1c38a7d122"
peer_key = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"
channel = "work"
direction = "out"
type = "status.v1"
review = "automatic"
max_bytes = 1024
ttl_seconds = 60
```

Replace **both example values**. Use a fresh private directory outside all workspaces for each exchange. `$source` and `$target` are the verified UUIDs. Transfer only the indicated JSON files.

```sh
# Recipient: send the signed question to the source.
umask 077
bay peer request "$source" work --id "$target" > request.json
# Keep body.nonce as $request. Give the source that ID independently.
bay peer answer "$target" work --request "$request" --id "$source" < request.json > answer.json
# Recipient: accept once. A retry of accept is rejected.
bay peer accept "$source" work --request "$request" --id "$target" < answer.json
# If terminal output was lost, recover the same receipt, not a new acceptance.
bay peer receipt "$source" work --request "$request" --id "$target" < answer.json
```

A retry of `answer` returns identical signed bytes, even after the worktree changes. Ask a new question for a fresh observation. Different signed answers to the same question conflict: the second never replaces the first. The shorter TTL runs from question creation. Receipt lookup requires the original signed answer, current approval and unexpired request. Maximum eight new exchanges per workspace per minute, 512 retained requests per registry. A stale candidate, changed approval, expired request or backward journal clock blocks reuse.

`--request` is optional but recommended, especially with concurrent
questions. Supply the ID you expected, not one copied from an incoming
answer. A different signed question cannot start a Git observation under
that pin, and a mismatched answer cannot consume a request or return a
receipt. Without a pin, the signed packet selects the request.

**Lost the manual question file?** On the recipient, list pending
questions for that exact source and channel. Match the original nonce
(`body.nonce`, also printed on output failure). Don't guess between
several requests. Use a new private file for the recovered packet.

```sh
bay peer requests "$source" work --id "$target"
bay peer request "$source" work --resume "$request" --id "$target" > recovered.json
```

`pending` lists only request IDs and Unix deadlines, earliest first.
Recovery reproduces the same signed question without charging another
request, extending its lifetime or contacting the source. It cannot
reopen an accepted, cancelled, expired or superseded request. Both
commands check local approvals and settle journal expiry. For direct
PINC routes use `prepare-poll` instead.

To abandon a pending manual or PINC question, run
`bay peer cancel-request "$source" work "$request" --id "$target"`
on the recipient. Use the manual question's `body.nonce` or the
`request` printed by `prepare-poll`. Cancellation is local: it blocks
acceptance of a delayed answer and does not contact the other host,
recall a sent question, stop an in-flight helper or refund quota.
Repeat the same command under the same uninterrupted approval before
expiry to recover the cancellation receipt. Accepted answers cannot be
cancelled. A new request is separate.
Cancellation adds a marker that older journal readers cannot interpret.

Remove the channel and approve the change on **both** ends to disconnect. Neither side can recall bytes already delivered to the other host. An offline recipient cannot learn of sender revocation immediately: an already issued answer can remain valid until its signed deadline unless locally revoked. Do not use a status receipt as a grant, an ownership transfer or proof of backup. Signed status is separate from the experimental PINC and database drills below.

### Optional private PINC and Vera exercise

Use synthetic notes only. This exercises a **pair on one host**, not remote discovery, persistent identities or database replication. The controller evaluates the current reciprocal approvals with [Vera](../../tools/bay-vera/src/policy.rs) before release and receiver review. A separate [PINC helper](../../tools/bay-pinc/src/transport.rs) carries only sealed bytes between two mutually pinned ephemeral peers on isolated loopback. The controller requires identical ciphertext back before marking the note staged. Neither helper can approve a filesystem write or expand a channel.

Build separately from the checkout. Review the optional dependencies and licenses before distribution. Place the binaries outside every workspace in the private host registry.

```sh
mkdir -m 700 "$BAY_HOME/helpers"
for tool in bay-vera bay-pinc; do
    cargo build --locked --manifest-path "tools/$tool/Cargo.toml" --target-dir target/helpers
    install -m 500 "target/helpers/debug/$tool" "$BAY_HOME/helpers/$tool"
    sha256sum "$BAY_HOME/helpers/$tool"
done
```

On **both** channel entries, below `review = "each"`, add `[peers.channels.bridge]` with `pinc_sha256` and `vera_sha256` set to the respective quoted lowercase digests. Approve both revisions independently. A missing binary, digest disagreement, timeout or denial blocks delivery; there is no downgrade to the ordinary local channel. Use `bay peer ... list` to check custody before retrying. Approval, expiry and cancellation still apply.

### One status exchange over PINC

**Did I already prepare a poll?** On the recipient, use
`bay peer requests "$peer" work --direct`. Unlike `prepare-poll`, this
never creates a question. It checks the approved direct route and
helper pins, settles expiry and reports only pending IDs and Unix
deadlines. It doesn't start a helper, sign a packet, contact the peer
or charge quota. Manual channels use `requests` without `--direct`.
A pending ID doesn't prove the peer hasn't seen the question; an empty
list isn't a delivery receipt. If preparation lost its output, compare
the ID in the diagnostic with this list before continuing.

For automation, save the request UUID **before** sending:

```sh
bay peer prepare-poll "$peer" work
# Save the returned request UUID as $request, then:
bay peer poll "$peer" work --request "$request"
bay peer poll-receipt "$peer" work "$request"
```

Preparation checks the local approval and helper pins and records a
single-use question against the local quota. It does not dial or print
the signed packet. Repeating it returns the same pending ID and deadline.
A pinned poll refuses a different, expired or already answered question
before dialing. It never substitutes a new question. If delivery is
uncertain, check the receipt first. An absent receipt is not proof the
sender never received the request.

If an accepted poll loses its output, keep the request UUID from stderr
or the sender's delivery receipt. On the same receiving Bay use
`bay peer poll-receipt PEER_UUID CHANNEL REQUEST_UUID` before expiry.
This checks the saved signed answer, original question, current policy
and helper pins and asks Vera again. It does not start PINC, refresh the
observation or extend the deadline. An unknown request, older receipt
without the signed packet, expired answer or changed approval cannot
return status. Only new direct poll acceptances retain the signed answer
in the private journal; older Bay readers cannot use that journal until
those records are retired and the extra field is gone.
On the next peer journal advance at or after the answer deadline, Bay
drops the answer and cached packet from active state. It keeps a spent
request ID until the question and rate-limit windows have both ended.
This is not secure erasure of previous journal copies.

For two directly reachable Linux hosts, first compare the UUID, `peer_key` **and** `pinc_key` shown by `bay peer identity` on each. Use the `status.v1` channel above. Install both helpers on each host as for the local note exercise. Instead of a note bridge, append this table to the status channel. These are documentation addresses, not reachable endpoints. Substitute your own dedicated local and remote IPv4 sockets, the **other** workspace’s `pinc_key`, and the checksums of **your own** installed helpers.

```toml
[peers.channels.direct]
local = "192.0.2.1:44888"
remote = "192.0.2.2:44888"
peer_node = "OTHER_WORKSPACE_PINC_KEY"
pinc_sha256 = "LOCAL_PINC_SHA256"
vera_sha256 = "LOCAL_VERA_SHA256"
```

Reverse the addresses on the other side. Use distinct unicast sockets with ports above 1023. Approve each new config separately. Do not open an internet-facing port for this test. The host operator needs a route between hosts; the agent's own network can remain off.

```sh
# Source operator: accept one authenticated request, then exit.
bay peer serve-status "$target" work --id "$source"
# Recipient operator, in parallel: request and verify one observation.
bay peer poll "$source" work --id "$target"
```

`serve-status` reports transport delivery, not the recipient's decision. Only `poll` prints the verified observation. The signed question and answer travel on a single PINC connection. Each controller independently requires its pinned Vera evaluator to allow the exact audience and signed answer digest. A missing helper, stale approval, bad pin or timeout fails the exchange. The manual commands cannot bypass a direct channel's helper requirements. Retry both commands after a connection failure; an unexpired pending poll uses the same question. No automatic listener, discovery, relay, database grant or workspace replication is enabled.

**Pausing during a poll.** A waiting direct listener or poll checks for
a local pause while waiting for input and closes its helper on detection.
The operator can pause during the network wait. A short local handoff
holds the workspace and registry locks; retry a busy pause and check
`pause-status`. Bay checks approval and expiry again before passing the
signed frame to the helper. A pause cannot retract a frame already
handed off or prove what reached the other device.

### Two-guest network drill

`python3 -I scripts/rust-pair.py` runs **two disposable Linux kernels on one host**, outside the Bay launcher. Each guest starts with an empty Bay registry, a local in-memory DefraDB.rs fixture and fresh identities. Only the two virtio NICs share the emulated Ethernet cable. There is no host network adapter, internet route, shared folder or host account in either guest. The operator test driver conveys public peer pins, the approved digest and length over the serial consoles; the synthetic record itself travels over PINC.

The driver disconnects the sender's NIC before dialing. The guest checks link loss, an incomplete handshake and unchanged local data. After reconnection it completes that same handshake, checks Vera permission, sends one record and waits for verified read-back. The recipient checks the peer, digest and audience before writing. Both guests check unrelated-reader denial, refused writes by the read-only principal, duplicate rejection and Vera denial without a grant. The sender revokes the transport peer and verifies that another dial is refused. Neither revocation nor a network outage deletes an already delivered record.

Use the paired shell [Q35 boot directory](#full-vm--q35-on-linux), the [private DefraDB fixture](../../crates/bay-catalog/fixtures/build-private-defra.sh), `bay-vera` and a matching kernel module tree. This lab uses the Arch Linux x86-64 library layout, including `libcrypto-awslc.so.1`, and `modinfo`, `zstd`, `jq` and user systemd. It needs KVM, two 1536 MiB guests, two vCPUs each and more than 8 GiB available before boot. Run as an unprivileged operator. Use only trusted local executables.

```sh
probe=$(cargo +nightly-2026-08-20 test --locked --manifest-path tools/bay-pinc/Cargo.toml \
  --features vm-lab --bin bay-pinc --no-run --message-format=json |
  jq -r 'select(.executable != null) | .executable')
python3 -I scripts/rust-pair.py --bay target/release/bay --probe "$probe" \
  --node "$BAY_DEFRA_NODE_BIN" --vera "$BAY_VERA_BIN" \
  --boot "$BAY_QEMU_BOOT" --modules "$kernel_release"
```

The base drill qualifies a **test-only, Bay-mediated projection**, not automatic DefraDB replication or independent hardware failure. The `vm-lab` probe is not compiled into the regular bridge. The saved private receipt contains input hashes, link transitions and guard observations, not token files or guest disks.

Add `--accounts` for the [separate Linux account rehearsal](../operator-boundaries.md#rehearse-separate-linux-accounts).
It adds GNU `cp` and `true`, `ldconfig`, `libacl`, `libattr`, Bubblewrap, Bash
and the Process runtime libraries to the guest image. The test creates
synthetic users and delegates a cgroup only inside the disposable guests.
Do not run the guest script directly.

Add `--pinc "$BAY_PINC_BIN"` to run the actual `serve-status` and `poll` commands between fresh workspaces on the two guests. This stage also needs `/usr/bin/ldconfig`, Bubblewrap 0.13.1, Bash and the Process runtime libraries. The recipient checks five distinct replies: no repository, clean commit, untracked file, cleaned tree and unobservable filter configuration. Only the second and fourth observations may report `clean`. Only public identities, clock alignment and readiness are coordinated through the consoles. The challenge and answer travel over the private virtual cable. The driver requires a recipient receipt and checks refusal on both ends after changing a helper or removing the grant.

The guest briefly holds both the boot archive and its expanded files in memory. The driver rejects combined fixture inputs above 560 MiB before starting either guest. Use stripped **copies** for large debug builds; never change an installed, pinned binary in place. For example, use `strip -o "$private/probe" "$probe"` and `strip -o "$private/bay-pinc" "$BAY_PINC_BIN"` and supply the copies to the driver. The drill records the digests of the binaries actually used.

#### Experimental placement across the virtual cable

Build `cargo +nightly-2026-08-20 build --locked --manifest-path tools/placement/Cargo.toml --features vm-lab` and add `--placement tools/placement/target/debug/bay-placement` to the pair command (adjust the target path if using `CARGO_TARGET_DIR`). Only the lab kernels run the scheduler. The normal Bay binary neither listens nor schedules work.

One guest offers a fixed arithmetic grade to the other over mutually pinned PINC. The test kills the worker after it journals its first result, cuts the NIC until the two-second lease expires, and rejects that late result. A new epoch requires explicit retirement. Repeated requests return cached results. The coordinator kills its decision writer after publication, reads back the exact committed grade before checking a duplicate, and verifies refusal after revocation. This is **not exactly-once execution**: the fixture runs twice, once per epoch. Neither side can supply a command, arbitrary payload or model.

Both guest binaries must speak placement lab version 3. Rebuild both
together: earlier peers cannot confirm revocation for a specific job
and epoch. PINC rejects them before dispatch. A final result is not proof
of a clean disconnect. The coordinator checks the end of replies before
finishing requests. The worker checks the end of requests before confirming
completion. A trailing byte in either direction prevents confirmation.

After killing
the decision writer, the supervisor starts a new verifier with just the
job pin. The writer requires the supervisor's original job pin and one
complete bounded result frame before saving a decision. Truncation,
a second frame or a different job prevents publication.
The verifier requires exactly one job pin followed by end of input.
The supervisor rejects trailing output, even after a valid result and
a successful helper exit.
The verifier reads the private journal, checks the job and
second epoch, and computes the expected outcomes independently. The
supervisor compares the returned record with the accepted result. This
does not recover a lost supervisor, peer identity or running lease.

The one worker slot requires a reservation for the exact pinned job and epoch. Reservation, heartbeat and start each check guest `MemAvailable` (minimum 32 MiB for this fixed task). A low-memory heartbeat withdraws the start window even if memory later recovers. A duplicate reservation cannot extend the two-second window. An expired reservation cannot start work, and a lost reply does not free a running slot. This checks guest headroom, not a physical RAM allocation guarantee; host admission remains separate.

Before each dispatch the coordinator requests a heartbeat for the exact
job and epoch. The worker independently refuses to start until it has
handled that heartbeat within the original reservation. Repeating a
reservation does not count. Retirement or worker loss discards the
heartbeat; a cached grade is never another start. The worker reports an
active reservation only while the original start window is open.
A delayed reply cannot extend either side's deadline. Each side uses its
own Linux boot clock, including suspend time recorded by that kernel.
The dispatcher checks again before polling a pending exchange and before
accepting a reply. This does not detect a paused hypervisor that also
freezes guest boot time. No shared wall clock or restart extension.
Reservation, heartbeat and first assignment reply share
one coordinator deadline. A timeout ends the exchange, even mid-frame;
the coordinator does not retry, release the slot or infer a result.
Even an immediate error or cancellation while reserving or checking
the heartbeat consumes that dispatch attempt. Do not resend it on
the same connection. A partial exchange cannot authorize a grade
or a replacement epoch.
A heartbeat does not prove that memory is still available;
the worker checks again at dispatch. This is a pre-start check, not
continuous monitoring of long jobs.
The coordinator accepts a new grade only after dispatching that exact
epoch once. An unsolicited grade cannot win even if all answers match.
A second heartbeat cannot authorize another dispatch. Repeating the
request to check a cached result never assigns a new epoch.

The supervisor allows two seconds each for a worker's initial job pin,
a local exchange, a decision-writer acknowledgment or an independent
decision read, including partial replies. These deadlines and the
18-second outer lab deadline check boot time on each poll and before
accepting completion. A resumed wait can fail even when the reply is
already buffered. Missing that
deadline stops the run and reaps the child. It does not release a
reservation, retry the work or certify that a write never reached disk.
An individual exchange cannot extend an existing lease. The outer lab
timeout still applies during orderly child shutdown and while waiting
for the operator's public pin or link-state reply. Each reply needs a
newline and at most 64 printable ASCII characters without spaces.

**Lost retirement or revocation acknowledgment.** The supervisor kills
the slot process after it saves each decision but before replying to the
coordinator. A separate read-only query must confirm the saved retirement
before the second offer. After revocation the restarted worker refuses
to reveal the cached result, retire the slot, reserve it or execute again.
The lab checks these decisions independently of the surviving connection.
It does not infer success from a disconnect.

The coordinator checks the late result against the dispatched job,
epoch and expected answers **before** requesting retirement. A mismatch
stops reconciliation with the worker's evidence still in place. Even a
correct late result cannot become the committed grade.

After reconnection, the late-result check, denial probes, retirement
and its read-back share one two-second recovery window. After the local
grade is verified, the duplicate check, revocation, read-back and denial
probes share another. Neither window extends a computation lease. A
missing reply ends the run without replay. Losing retirement evidence
cannot authorize epoch two; losing revocation evidence does not erase a
committed grade or prove revocation.

The worker records the reservation before acknowledging it. A restart
loses the local deadline, not the claim on the slot. Repeating Reserve or
Assign cannot reopen that epoch. The coordinator must retire it explicitly.
If recording the start takes the rest of the lease, the worker reports
interruption without producing a grade.

A restarted worker checks the saved job, epoch and fixed result before
returning a cached answer. Before each request the running worker also
compares the journal with its in-memory state. A missing or contradictory
record ends the exchange without reporting a cached result or advancing
the epoch. The first free slot requires an absent record; a persisted free
slot must reflect explicit retirement. Both sides limit local evidence to
512 bytes and require a private, single-link regular file. Writers keep
the published file open until directory sync and a final identity and
metadata check. A failed check withholds acknowledgment and leaves the
evidence for review. Recovery also checks the record after directory sync.
A replacement during that step invalidates the read, even if its contents
match. This assumes a single writer. It does not detect rollback to an
older valid record across a restart.

Leases and grades must carry named fields on both the wire and disk.
Positional substitutes cannot reserve a slot or confirm an earlier
decision, even when the numbers match. The job bytes and answer list
remain arrays.

Both journals are on disposable guest filesystems. The supervisors, PINC sessions and running kernels survive. Before enabling placement on real machines, use two independently administered devices with separate disks and verified identities. Test simultaneous disconnection, cold restart on both sides, late and conflicting receipts, lost acknowledgements, withdrawal and retirement of the original writer. Require recovery of one authorized decision without making two writable copies. A copy of a VM on the same host cannot demonstrate independent power loss or device custody.

#### Native DefraDB replication trial

Pass `--replica` to run a **separate** native P2P check in those same two guests after the scoped copy. Build this fixture against the trusted, disposable directory printed by `build-private-defra.sh`, not a production node directory.

```sh
bash crates/bay-catalog/fixtures/build-replica.sh "$fixture_dir"
python3 -I scripts/rust-pair.py --bay target/release/bay --probe "$probe" \
  --node "$BAY_DEFRA_NODE_BIN" --vera "$BAY_VERA_BIN" \
  --boot "$BAY_QEMU_BOOT" --modules "$kernel_release" \
  --replica "$fixture_dir/target/debug/bay-native-replica"
```

The second trial uses a new pair of native DefraDB nodes, a synthetic `BayOffer` collection and new peer keys. Each guest admits only the other's public peer ID. An explicit direct dial names the private address and expected ID. The test driver compares document IDs and version CIDs returned by independent queries. It never copies the document. A successful push alone does not count as a merge. Removing the replicator and dropping the peer must leave the subsequent write local during the observation window.

The native fixture separates document and transport principals. Anonymous subscription and reading as the network operator must fail. The sender's network operator can connect, disconnect, add and remove a replicator. The receiver's operator can subscribe and unsubscribe. The receiver's document reader has no write grant. The independent local owners configure the schema and grants only.

The native trial does not put Vera in front of every database protocol message. The first trial tests Vera at the application boundary. Keep private journals, conversation content, grants and policy out of native replication. Neither trial enables a production network service.

## Inspect the observation catalog

`bay observe` and `bay catalog query --json` use the local observation journal. Do not grant administrative privileges to get a remote projection working.

`bay observe` records a stopped workspace without finishing interrupted
operations or cleaning up a stale terminal socket. Finish Stop or recovery
first. Plain observation checks the original folder's identity for Live;
all additional samples require a stopped Draft. The highest selected
format wins: plain v1, Git v2, barrier v3, recovery v4, profile counts v5,
one profile revision v6, verified checkpoint v7, Restore receipt v8 and
approved policy v9. Standalone local staging uses v10 and peer identity
uses v11. Upgrade readers first;
older readers cannot replay journals that contain newer records.

**What evidence had Bay recorded by a particular event?** Add `--at`
with a positive journal sequence to `catalog identity`, `policy`,
`staged`, `receipt`, `checkpoint` or `profile`. For example:

```sh
bay catalog policy 7 --id "$id" --at 42
bay catalog identity 7 --id "$id" --at 42 --defra
bay catalog staged "$exchange" --id "$sender" --at 42
bay catalog receipt "$receipt" --id "$id" --at 42
```

`sequence` identifies the last matching observation at or before
`through` (42). `cursor` is the full journal position verified. Future
positions and missing evidence fail. Later conflicting claims about the
same recorded identity, policy or receipt still block the lookup.
`--defra` checks the entire selected workspace projection, including
newer observations. No historical result can authorize a peer action.

**Know the time but not the event number?** On the same six lookups,
replace `--at` with `--at-ms` and an inclusive Unix timestamp in
milliseconds. For example, to inspect the last verification before an
incident, using the time from an independent incident log:

```sh
bay catalog checkpoint "$history" origin --id "$id" --at-ms "$when_ms"
bay catalog policy 7 --id "$id" --at-ms "$when_ms" --defra
```

`through` is the last journal sequence across all Bays at or before
the cutoff, including every event in the same millisecond. `sequence`
can be earlier because another Bay or evidence type came next. The
timestamp is when Bay **observed** the evidence, not when a checkpoint
was created or an exchange took place. No matching observation means
no answer, not a clean state. If the journal clock moved backwards,
even after the requested time, use a trusted sequence instead.

**Which local key was present before a pairing change?** For a stopped
Draft that already has a peer identity, explicitly sample the SHA-256
fingerprint of the raw public status key and the approved settings
generation. No remote peer, PINC connection or key creation is involved.

```sh
bay observe --id "$id" --peer-identity
bay catalog query --id "$id" --timeline --sample peer-identity --json
bay catalog identity 7 --id "$id"
bay catalog identity 7 --id "$id" --defra
bay catalog rebuild --defra --id "$id" -n
```

Use this flag alone. Missing identity, paused communication and pending
peer configuration block sampling. Bay also refuses settings older than
the peer journal's recorded revision or a different lock at the same
generation. An observation does not advance peer custody. The signed observation adds
`peer_identity.generation` and `peer_identity.peer_key_sha256` to
ordinary Draft metadata. Group summaries omit the fingerprint. The
private projection includes it: check `missing_peer_identities` before
replay. A fingerprint can link observations across devices. It is **not**
a PINC key, operator signing key, pairing approval, ownership claim or
proof that a device can still answer. Settings generation is not a key
rotation counter.

`catalog identity 7` looks up **settings generation 7**, not journal
sequence 7. Compare `sequence` and `observed_at_ms` with the current journal
`cursor`. A missing observation or conflicting fingerprints within that
generation is an error, even if a later sample repeats the first key. Inspect
the timeline rather than treating the last key as a winner. `--defra` also
requires the complete private projection for that workspace to match.
Neither lookup creates a key, contacts the peer or changes pairing.

**Did I release the offer?** From a stopped sender Draft, use the exchange
UUID from the local `peer release` review. This verifies the sealed local
journal and its staging receipt, without opening the offered content.

```sh
bay observe --id "$sender" --staged "$exchange"
bay catalog query --id "$sender" --timeline --sample staged
bay catalog staged "$exchange" --id "$sender"
bay catalog rebuild --defra --id "$sender" -n
```

`catalog staged` finds the last matching signed observation even if later
samples omit the exchange. `sequence` and `observed_at_ms` describe that
sample; `cursor` is the journal position checked. Add `--defra` to require
the sender's private projection to match, not to update it. Missing
evidence is not a rejection. No query contacts the recipient.

Use this sample alone. A pending offer, wrong sender or missing proof
cannot add an observation. A staged offer can later expire, be cancelled
or receive a private decision. **Staging never proves delivery, acceptance
or Apply.** The signed v10 observation adds only the outgoing exchange
UUID to normal Draft metadata. Group observation reports include it if
this is the latest sample. The ID can link activity across reports.
Check `missing_staged` before replay to the private node; older catalog
readers cannot read a journal containing v10. The catalog cannot release
or retrieve an offer. No device status packets are included.

**Which settings were approved?** `bay observe --policy` samples the
generation and SHA-256 of the exact `bay.lock` bytes Bay validated. It
does not record `bay.toml`, pending settings, credentials or policy text.
Compare `policy.lock_sha256` with checkpoint provenance, or compare two
positions with `bay catalog query --at`. This is a sampled history;
intermediate approvals can be absent. A digest may identify a known
configuration. Check `missing_policy` before privately replaying records.
The catalog cannot restore settings, authorize access or prove enforcement.

**Which Bays follow changed profiles?** Run `bay observe --profiles` on
each selected Bay and inspect `bay catalog query --json`. `profiles`
counts approved fixed references (`pinned`) separately from followed
heads: `current` matches the approved revision, `changed` differs, and
`unavailable` could not be resolved. These are samples of published heads,
not checks of host source edits, candidate settings, managed files or
whether adoption would succeed. No proposal is installed. Names, hashes,
paths and contents stay out of the sample. A plain observation supersedes
the sample without deleting history. Check `missing_profiles` in the
private replay preview before submitting historical records.

An absent `profiles` field means **not sampled**, not zero changes.
All followed heads use one catalog read. If a publisher holds the catalog,
the observation records every followed head as `unavailable`; fixed pins
still count as `pinned`. Sample again after publication to clear the alert.

`bay catalog query --profile-review` lists the latest observations
with changed or unavailable followed heads, plus rows with no profile
sample. A fixed pin alone does not need channel review. The query does
not read the current channel or list Bays that have never been observed.
Use `--max-age-ms` to require recent observations. Check proposed settings
on the selected Bay with `bay config refresh --id "$id" -n`.

**Which revision did I actually approve?** For a private audit, select
one SHA-256 from `active.pins` in `bay config explain --sources` (the
part after `@`). Use `bay observe --profile-revision "$digest"`. This
also records profile counts. The digest must uniquely identify an
approved profile. A proposed digest does not select an earlier approval.

The signed v6 sample adds `profiles.revision.approved` and `head.state`:
`pinned`, `unavailable` or `published` with `sha256`. The latter is the
published head at sampling time, not a claim that adoption succeeded.
Compare historical samples with `catalog query --at`. Omit this flag for
counts only. **Digests can identify known configurations** and appear in
host command arguments and private projections, including group member
reports. Review `missing_profile_revisions` before replay. Earlier readers
cannot replay v6 journals. No names or file contents are included.

**What was the last observed head before an incident?** Use the approved
digest, not the proposed head. Choose the last journal sequence you want
included. Omit `--at` to search through the current journal.

```sh
bay catalog profile "$digest" --id "$id" --at 12
bay catalog profile "$digest" --id "$id" --at 12 --defra
```

`sequence` identifies the matching sample, `through` the inclusive cutoff,
and `cursor` the verified journal end. A later counts-only sample does not
erase an earlier observation. A later explicit `unavailable` replaces the
prior head; Bay does not fall back to a successful lookup. The result
describes that digest at sampling time, not whether it remained approved
or what the channel serves now. `--defra` also checks the entire workspace
projection, including events after the cutoff.

**Was a particular checkpoint readable?** On a stopped Draft, get
`history_id` and `id` from `bay checkpoint list --point origin` or
another retained point. Run `bay observe --checkpoint "$history_id" "$id"`
using those two values. The history UUID prevents a Reset from silently
substituting a different Beginning. Bay verifies the selected manifest
and stored objects before recording `verified_point`: history and point
IDs, creation time, cause, workspace/host/paired coverage, pin and
protection at observation. No file names, labels, content hashes or
conversation details are included. This does not decrypt a conversation
or prove the point is still retained. This flag does not imply `--recovery`.
Review `missing_verified_points` before private replay.

**Find that verification later.** This works even if a later observation
recorded something else. Copy all three IDs from the original observation:

```sh
bay catalog checkpoint "$history_id" "$point" --id "$workspace_uuid"
bay catalog checkpoint "$history_id" "$point" --id "$workspace_uuid" --at 27
bay catalog checkpoint "$history_id" origin --id "$workspace_uuid" --defra
```

`--at 27` asks whether that exact point was pinned or protected at its
last verification through journal entry 27. Intervening observations
about other points do not hide it. `sequence` identifies that verification,
`through` the inclusive cutoff and `cursor` the verified journal end.
A missing earlier sample is not proof the point was unpinned. A new
Beginning after Reset has a different history UUID. Even after the cutoff,
a contradictory creation time, cause or coverage for the selected point
invalidates the match. `--defra` also checks the entire workspace projection.
This is historical evidence, not a substitute for `bay checkpoint verify`.

**What did Restore record?** Select an ID from `bay checkpoint receipts`
and run `bay observe --restore-receipt "$receipt"` on a stopped Draft.
Bay verifies the retained Undo preimage before recording `verified_receipt`:
receipt and history UUIDs, creation time and action. Full and selected
Restores identify their checkpoint; Undo, peer and Trial imports omit
the source ID. No selected path, peer name or file digest is recorded.
The result does not prove current checkout contents, successful agent
recovery or that Undo still applies. Even an older history can retain
an extractable preimage. Preview `missing_verified_receipts` before replay.

To find the last recorded verification even after later unrelated samples:

```sh
bay catalog receipt "$receipt" --id "$workspace_uuid"
```

Use both canonical UUIDs. This returns only the recorded receipt, workspace,
observation sequence and timestamp, and verified cursor. It never opens
the project or rechecks today's objects. A missing observation is not a
missing Restore. Conflicting claims for the same receipt fail rather than
selecting the newest. `--defra` also checks the selected workspace's
entire projection, including later unrelated observations.

**Did my checkpoint history change since export?** Run
`bay observe --recovery` and then `bay catalog query --id "$id" --json`.
The optional `recovery` field shows the latest and protected checkpoint
IDs, retained count, and last verified full export receipt status.
`export.state` distinguishes `not_recorded`, `unavailable` and `recorded`.
For a recorded receipt, compare `verified_unix_seconds`,
`generation_matches_export` and `index_matches_export` (null for older
receipts without an index digest). A match does **not** verify the
archive still exists, include unsaved edits or check checkpoint contents.
No archive path, digest, conversation metadata or label is recorded.

Group observations use only the latest sample per member. A subsequent
observation without `--recovery` omits it, but earlier samples remain
eligible for private replay; preview `missing_recovery` before submitting.

`bay catalog query --recovery-review` lists observations with missing
samples, unavailable receipts, no comparable index, changed settings
generation or changed history. Only a recorded match on **both**
generation and checkpoint index is omitted. A rename alone can change
generation. This is not an archive availability check; a deleted archive
may still have a matching receipt. Use group coverage for unobserved Bays
and `--max-age-ms` for sample age, not backup age.

**Which barrier was approved?** `bay observe --barrier` records the
stopped Draft's approved provider (`process`, `container`, `gvisor`,
`microvm` or `fullvm`), not a proposed change or proof of enforcement.
Combine with `--git` for a single observation.
This does not record image names, paths or policy. `catalog query` and
`group observations` show `barrier` only when present in the latest
sample. Private DefraDB replay includes earlier samples too. Its
`--dry-run` counts them in `missing_barrier`; one gap can count towards
both Git and barrier disclosure. Omit `--barrier` to avoid recording it.

**Did I leave uncommitted work or commits ahead?** Opt in on a stopped Draft:

```sh
bay observe --id "$id" --git
bay catalog query --id "$id" --json
```

The read-only Git probe runs locally, without fetching. `git.state` is
`repo`, `not_git` or `unknown` (probe failed). For a repository,
`git.dirty_paths` counts working tree changes; `git.tracking` gives
`ahead` and `behind` against the local upstream ref, or `null` when no
reliable comparison exists. These aren't the top-level `dirty` and
`--unapplied`, which compare the Draft to its reconciliation base.
Group observations show the same sample, not a new probe. A later plain
`bay observe` omits Git instead of repeating old counts.

Run `bay catalog query --git-review --json` to find observations with
edits, commits ahead or behind, missing tracking or an unknown Git state.
A row without `git` means **not sampled**, not clean. Only a recorded
non-repository or a clean tree even with its local upstream is omitted.
Use `--defra` to require a verified projection of the same selection.
No Git probe runs. Unobserved Bays are absent; check group coverage for
gaps. Use `bay list --git-review` for a new local check. `--unapplied`
is a separate filter and cannot be combined with `--git-review`.

**Before opting in:** `--git` alone adds a signed v2 event.
Older readers cannot replay that journal. Existing v1 records stay intact.
Git fields contain no paths, branches, commit IDs, provider or remote URLs.
Counts persist in history even after another observation replaces the
latest view. `catalog rebuild --defra` includes that history in the private
projection. Do not use `--git` if those counts must stay out of it.

Press **g** in `bay -i`, search `:coverage` or type `coverage` in
plain mode for a read-only summary of the selected Bay's groups. Each
group uses the same local journal snapshot and a 60-second window.
`unknown` is a subset of recent samples with an unknown phase or missing
unapplied-path count. No sibling names or IDs, network query or implicit
refresh. Reopen to check again. **G** lists the memberships themselves.

**Recent Git** counts only members with a recent observation. The review
count uses the same rule as `catalog query --git-review` and includes
the **not sampled** subset. A failed probe counts for review but was
sampled. Missing, expired and future observations appear separately;
zero recent Git issues doesn't clear those gaps.

**Recent profiles** counts members, not channels. A recent observation
with changed or unavailable followed heads counts once, as does a member
whose recent observation omitted `--profiles`. The latter also appears
in **not sampled**. Neither console contacts profile sources for this view.

**Recent recovery** uses `catalog query --recovery-review` on the same
recent members. For example, `2 for review (1 not sampled)` means one
missing recovery sample and one sample without a matching full export
receipt. No checkpoint IDs or sibling workspace names appear here.
Check the archive separately even if the review count is zero.

**Which members haven't been observed recently?** Run
`bay group observations backend --max-age-ms 60000`. This includes
every UUID in the named group at the reported revision, even missing or
quarantined members. Check `coverage.all_recent`, not just exit status.
Each row distinguishes `recent`, `missing`, `expired` and `future`. A
recent observation may still have unknown phase or `null` unapplied path
count. These are last observations, **not** current registration, Git
status, backup readiness or access permission. Use `bay observe --id UUID`
to record a fresh sample separately. `--defra` requires a match for the
entire private operator projection, including rows outside the group;
it does not fall back to local results. No peer receives this report.

**When did we last check Git?** Add `--sample git` to find each member's
last observation containing Git evidence. Other group choices are
`recovery`, `profiles` and `barrier`. An explicit unknown counts; no
matching event means missing. Each member reports one complete group
row from that event, not a blend with newer phase or file counts.
Freshness uses that event's own timestamp. A later plain observation
does not refresh the sample. `coverage.sample` echoes the selection.
Without the option, the latest observation still wins even if unsampled.
Cutoffs work in either mode and `--defra` still verifies the full projection.

To compare the **same selected membership** against earlier evidence:

```sh
bay group observations "$group_uuid" --revision 7 --max-age-ms 60000 --at 12
bay group observations "$group_uuid" --revision 7 --max-age-ms 60000 --at-ms "$unix_ms" --defra
```

This does **not** reconstruct historical membership. A member first
observed after the cutoff appears as `missing`. The inclusive cutoff
limits evidence, not verification: `cursor` still reports the full
verified journal. `coverage.as_of_sequence` is the last included sequence
(zero before the first observation). For time queries `cutoff_ms` records
the requested time and includes ties. Age still uses the inspection
clock (`coverage.as_of_ms`), not the historical cutoff. Use one cutoff
only. A backward clock history blocks time queries; use a sequence instead.

**What was recorded before the change?** Use an earlier `sequence` from
an observation or a saved journal cursor:

```sh
bay catalog query --at 12 --id "$id" --json
```

This returns the last observation per selected workspace **through**
sequence 12, not just event 12. Bays first observed later are absent.
Review filters run on those historical rows. `as_of_sequence` is the
requested cutoff; `cursor` is the full verified journal position. Even a
historical lookup checks the later signature chain and, with `--defra`,
the entire selected projection. Age is measured from now. The sequence
is local to this journal, not a wall-clock time or proof of continuity.
No continuation is issued. Do not combine `--at` with `--after`, `--since`
or `--max-age-ms`. This is an inspection, not a Restore.

For a clock cutoff, use `bay catalog query --at-ms "$unix_ms" --json`
instead. Copy `observed_at_ms` from a prior observation. This includes
**all** events at that millisecond; the highest sequence wins for each
Bay. `as_of_ms` echoes the cutoff and `as_of_sequence` gives the last
included journal position (zero before the first record). Later samples
can change a repeated time lookup. If signed timestamps ever move
backwards anywhere in the journal, use `--at` instead. Timestamps reflect
the recording host's clock, not independent proof of when work changed.

**Did this journal retain a previously observed prefix?** Save a signed
head outside the registry in a new private file, then check it later:

```sh
(umask 077; set -C; bay catalog anchor > observation-head.json)
bay catalog anchor --check < observation-head.json
```

To save the prefix visible at an incident time, use
`bay catalog anchor --at-ms "$unix_ms"` in place of `bay catalog anchor`
when creating the file. This includes every observation at that
millisecond across the registry. A cutoff before the first observation
or a backward clock anywhere in the journal fails. The exported anchor
binds the resolved **sequence**, not the time. Keep the original file:
a later observation with the same timestamp can change a repeated
export. Use `--check` alone to check that saved position.

The JSON contains only the issuer public key, sequence, observation digest
(`head`) and its existing signature. It can correlate registries; keep it
private. Use `--at 12` to export an earlier head. `--check` reads one
anchor (up to 1024 bytes), verifies the current chain, and compares that
exact signed position. `matched_sequence` may be lower than
`verified_cursor` after new observations. Add `--defra` to also require
the full private projection to match. A missing, shorter or divergent
prefix fails; never replace a trusted copy just because comparison failed.
An anchor cannot establish what was never recorded, detect rollback
after its own sequence, or protect against losing both copies.

**What happened between two observations?** Use the timeline to see
every signed sample for one Draft, oldest first. The ordinary query
shows only the latest one.

```sh
bay catalog query --timeline --id "$id" --limit 20 --json
bay catalog query --timeline --id "$id" --since "$continuation" --json
```

**Check one generation without exposing other samples.** Run
`bay catalog policy 7 --id "$id"` for the last signed observation of
the approved lock at generation 7. `--defra` also verifies the private
projection. The response gives the workspace, sequence, observation
time, verified journal cursor and policy generation and SHA-256 only.
It refuses an unobserved generation or disagreeing digests for the
same UUID and generation. Use the policy timeline to investigate.
This is historical evidence, not the current lock, operator signing
keys, service grants or permission to run.

**Which policy was active before a failure?** Use
`bay catalog query --timeline --id "$id" --sample policy --json`.
Compare the recorded generation and digest with the sequence of the
incident. Other choices: `git`, `barrier`, `recovery`, `profiles`,
`checkpoint`, `restore-receipt`, `staged` and `peer-identity`. Only events containing the selected
sample count toward the page limit. An explicit unknown is still a sample.
You get the entire matching observation, not a redacted subset. Keep the
same `--sample` when resuming. This filter never limits verification.

When `more` is true, resume with `continuation`, **not** `cursor`.
If the output pipe closes early, discard the partial response. Repeat
the read from the last fully received token, not a token from a failed
command. Querying does not append an observation.
The cursor is the verified end of the journal, including other Bays.
A page returns 1–100 events (default 20), or none when caught up.
Save the final token to see later events. Keep the same UUID and
`--defra` choice. You can change the page size. Projection verification
covers the whole selected history, even events beyond this page.
Do not combine with review filters, age limits, `--after` or cutoffs.
Gaps between sequence numbers can be other Bays. A sample records what
was observed then, not everything that happened or what is true now.

**When was one thing last checked?** A later observation may omit Git
or profiles. To retrieve the last event that actually included the
evidence, use the same sample names as the timeline:

```sh
bay catalog query --id "$id" --latest-sample profiles --json
bay catalog query --id "$id" --latest-sample git --at 42
```

This returns one whole event or no rows, never a mix of newer and older
fields. Explicit unknowns count. `--max-age-ms` without a historical
cutoff checks that event's own age and refuses missing evidence.
Use `--at` or `--at-ms` to look back. Later signatures and the optional
private `--defra` projection still have to verify. No continuation, paging
or review filters apply. This is not a live readiness check.

**Reconnect without skipping a replaced journal.** Save `continuation`
from a successful JSON response, including one with no matching rows.
Keep the same `--id`, `--defra` selection and optional filter
(`--unapplied`, `--git-review`, `--recovery-review` or `--profile-review`):

```sh
bay catalog query --id "$id" --json
bay catalog query --id "$id" --since "$continuation" --json
```

An empty journal has no token. A shorter journal, different signing
identity or changed signed prefix fails rather than silently skipping
rows. Check the registry before starting over. A numeric `--after` only
checks position and cannot detect a replacement of the same length.
Do not combine the two. Results still show the latest observation per
Draft, not every intervening event or a list of removals. A token is not
an access grant or proof that the files are current.

`bay catalog query --id UUID --max-age-ms 60000 --json` requires an observation no more than one minute old. Missing, expired or future observations fail the query, even behind `--after` or `--unapplied`. Without `--id` the limit covers each workspace in the journal, not unobserved registrations. `--defra` also requires the private projection to match that journal prefix. Neither a matching replica nor a recent observation proves the files are still unchanged. A recent unknown remains unknown. This command never refreshes workspaces or grants access.

Each DefraDB operation uses one private `defra.sock` listener. Linux
must provide `/proc/self/fd`. Replacing the listener during a query or
replay interrupts the operation; check the approved service and preview
again. This checks local socket continuity, not the identity of a node
behind a relay.

**Choose what to replay after a disconnect.** On a trusted host,
`bay catalog rebuild --defra -n --json --by-workspace` compares the
whole private projection using only query access. `reviews` lists just
the workspace UUIDs with gaps, in UUID order. Empty means no gaps at
that cursor. Every row is an independent scoped preview. Check its
`selected`, `missing` and disclosure counts, then use only that row's
`workspace` and `plan_id` in the confirmation below. There is no batch
confirmation in this output. Submitting one row does not change its
siblings' reviews unless the journal or their gaps change. The scan
can reveal other workspace IDs locally; use `--id` for one Bay only.

`missing_unapplied_counts` counts records that disclose an unapplied
change count, including zero. It is not the number of changed paths.
Disclosure categories can overlap. Every record includes identity,
phase, observation time and chain metadata.

**Review a small batch first.** `--limit 1` through `--limit 100`
selects the oldest missing observations in journal order. Without a limit
the review covers every gap in scope. With `--by-workspace`, the limit
applies separately to each proposed workspace, never as a batch approval.

```sh
bay catalog rebuild --defra --id "$id" --limit 5 -n --json
bay catalog rebuild --defra --id "$id" --limit 5 --confirm "$plan_id" --json
```

`missing` counts **all** gaps in scope. `submitting` counts the reviewed
batch only. `missing_git` and the other disclosure counts cover only this
batch. `submitting_record_bytes` measures UTF-8 bytes of those signed
records, not network traffic. A small limit does not reduce the scope
of the integrity check. Bay compares the complete selection before and
after submission, including which records should still be absent.

Check `added`, `verified` (including previously present observations) and
`remaining` after a limited replay. If anything remains, preview again.
The previous approval cannot advance another batch, change its limit or
authorize unlimited replay. A partial projection still fails `--defra`
queries for that scope. A failed write or lost reply may have left some
records in place; always get a new preview.

**Replay one Draft without submitting its siblings.** Use the exact UUID
from the signed observations. A scoped replay needs a fresh confirmation:

```sh
bay catalog rebuild --defra --id "$id" -n --json
bay catalog rebuild --defra --id "$id" --confirm "$plan_id"
bay catalog query --defra --id "$id" --json
```

Check `workspace` and `selected` (all samples for that UUID), not just
`cursor` (the whole local journal). The complete local chain is verified.
Only that UUID's observations are compared, and only reviewed gaps are
submitted. Their sequence numbers,
predecessor hashes and common operator identity can reveal that other
events exist. This uses the same private audience, not a new access rule.
An absent UUID fails. A whole-journal confirmation cannot be used for
one workspace or vice versa, even if all events belong to that workspace.
After interruption repeat the scoped preview. Whole-catalog queries
remain stale until every gap in their scope is filled.

Only one local rebuild can submit from the same journal at a time.
Observations and previews remain available during replay; a newer event
will need another replay. This does not coordinate separate copies of
the journal or other writers to the service.

**Before replaying private observations**, run
`bay catalog rebuild --defra --dry-run --json` (or `-n`). The query
identity reads the operator's projection without a write probe or rebuild
credential. `cursor` counts signed local records; `missing` counts gaps,
including older samples superseded by later observations. `missing_git`
is the subset of those gaps containing Git status. Conflicting or duplicate
rows fail the preview. This is not approval or a test of write access.
Use `bay catalog rebuild --defra --confirm PLAN` with the returned
`plan_id` to require the same encoded records (including signatures)
and exact missing set before submission. A changed selection, even at
the same count, requires a new
preview. Execution still probes anonymous denial before disclosing the
audience. The plan does not attest the service identity or lock the remote
store. A partial send or lost reply calls for another preview, not a blind
retry. Bay refuses an unreviewed rebuild even without `--id`; omitting it
selects the entire private journal. `--json` changes output, never approval.
Verify independently with `bay catalog query --defra`.

For a synthetic private catalog, follow the [pinned DefraDB.rs fixture](../../crates/bay-catalog/src/lib.rs). Scoped replay and independent verification use separate non-admin identities on isolated loopback. `bay catalog rebuild --defra` repairs gaps; `bay catalog query --defra` refuses a stale projection. The v0.20.0 release does not honor the required direct grants. Do not grant admin as a workaround.

To test the boundary between DefraDB and peer delivery, run
[the disposable projection drill](../../scripts/rust-peer-projection.py)
with `--bay PATH --node PATH_TO_BAY_PRIVATE_DEFRA`. It needs Linux,
Bubblewrap, Git, `ip` and `socat`. Use the fixture, not a production
node. The drill verifies that a partial projection cannot supply a new
review flag. Once a private offer is recorded, the peer journal can
recover it without DefraDB. Release and receipt still require approval.

**Not a release replacement:** arbitrary OCI images, unpaired legacy guests, continuous remote synchronization and complete backup compatibility remain outside this preview. See [the release gates](../../PLAN.md).
