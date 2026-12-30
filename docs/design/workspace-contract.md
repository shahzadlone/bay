# Bay is a workspace, not a runtime

**Approved product direction · illustrative interface.** This supersedes earlier rankings, fixed fleet counts and suggestions of a universal engine default. It does **not** change existing installations. Use the [Go release guide](../getting-started.md), [Rust preview reference](../reference/rust.md) and [daily readiness decision](../acceptance.md#daily-agent-readiness) for actual use. Implement in [delivery order](../planning/README.md). The examples below are design sketches.

[Implementation plan](../../PLAN.md#modular-delivery-contract) · [Approved engineering decisions](../../PLAN.md#engineering-decisions-and-verification-gates)

Start from a developer's ordinary folder and terminal. Keep the working set, edits, private home and chosen conversation, even when the protection mechanism, name, host or tool changes. The product should ask **what can this project do, where do edits land, and how can I undo them?** It should not require expertise in virtual disks. No hosted service, paid model, registry login or new hosted identity is required for local use.

## Decision register

| Decision | Reason and boundary |
|---|---|
| No preferred barrier for everyone | Try the lightest **confined** option satisfying this operator's requirements first. A kernel boundary, particular engine or exact toolchain can be mandatory. Never optimize away an explicit requirement. |
| A barrier is replaceable | Keep one identity, timeline and workflow. Plan → review → verify → switch, with one active writer. No background conversion. [Compare providers](portable-workspaces.md#provider-contract). |
| Location, file ownership and permissions are independent | A remote machine is a location, not a barrier. A host shortcut is not a writable link. [Live Mode — Original Workspace, Draft Mode — Copy Workspace, Apply and recovery](checkpoints.md). |
| Balanced networking for new personal development profiles | Useful approved services without unrestricted access to host, LAN or arbitrary destinations. No implied account, provider, payment or general Internet access. Existing `off` projects and restores stay off. |
| Never trade recovery for speed | Never rewrite a point. Protect `origin` initially, then the [last matched Apply](checkpoints.md#last-matched-apply). Protect history outside the writable workspace. Show the cost. Git publication is a separate decision. |
| Prefer use without disclosure | Service requests, sealed objects, plaintext reads and ordinary copies are different rights. [Protected inputs and Docker sbx](protected-inputs.md). |
| Communication is opt-in at both ends | Host-controlled, typed and revocable. No ambient peer filesystem, management socket or transitive trust. [Peer protocol and DefraDB.rs](peer-channels.md). |
| Measure penalties relative to ordinary work | Time to usable prompt, incremental resident memory, build and Git latency, disk reuse and recovery reliability. Counts follow hardware and workload. [Three Linux process pilots](process-pilot.md). |

## One vocabulary, one identity

- **Bay**: one durable workspace. Require a human name at creation, whether via CLI or the picker. Suggest the repo basename but require confirmation; noninteractive create without a name fails. Multiple Bays can use the same repo. A **run** is one live execution epoch. A **session** is a terminal or native conversation within a Bay, not its identity.
- **ID**: a host-generated UUIDv4 allocated once, checked for collisions including tombstones. Canonical storage and all references use the full ID. A short prefix or human name is for local selection only, never an authenticated identity. Normalize names to NFC, reject blank, path/control and misleading reserved names, prevent case-folded duplicates in the local library. On import collisions request a new label, never merge. Reject ambiguous names across libraries. Escape labels in terminals.
- **Rename**: preview `bay rename --id UUID --name 'Defra experiments'`. Under a registry lock, compare expected metadata revision, update the display record and lookup index durably, emit a rename event. Recover interrupted index changes from committed records. A stale name must not retarget a pending action. No directory moves, token reissue or history rewrites. Session Map stores the UUID and optional independent display alias; old receipts retain historical labels and show the current name beside them. Rebinding a folder is a separate reviewed action.
- **Barrier**: technical isolation contract. **Engine**: implementation and version. **Mode**: **Live Mode — Original Workspace** (`original`, immediate host edits) or **Draft Mode — Copy Workspace** (`copy`, persistent separate files). Neither identifies runtime status or strength of isolation. **Binding**: optional host shortcut or independently approved physical root. **Profile**: reusable defaults and requests, never a grant. **Checkpoint**: immutable project-tree point. **Cold backup**: all durable volumes and dependencies sufficient to reconstruct a stopped workspace, not process memory.
- One UUID can have many checkpoint IDs, run epochs and native conversation IDs. Authority binds UUID + owner + generation + active policy revision + run epoch, not a PID, executable name, folder, display name or Git URL. A move preserves UUID and advances ownership; a fork gets a fresh UUID and no permissions. A read-only ancestry link is not a write lease.

Today `bay` uses project slugs. Upgrade by inventorying stopped registrations, backing them up, creating a durable one-to-one old-owner/slug-to-UUID migration manifest and rewriting reviewed references transactionally. Keep old archive identities verifiable. Reconcile the picker, bindings, grants, worker ancestry, automation, Apply bases and receipts before switching; invalidate old approvals. Abort on unknown bindings or collisions. Never infer identity from names or move active VM files.

## Daily experience

1. **Once**: choose trusted tools, optional account slots, protection requirements, network services and reusable profiles. Detect capabilities from the actual launching account and scope. Herdr and Session Map remain outside the agent boundary. A bare `bay` in an unknown folder offers a reviewed creation plan; it never auto-enrolls, runs repo hooks or opens an unconfined shell.
2. **Create**: name it, choose Live Mode — Original Workspace or Draft Mode — Copy Workspace, select requirements or a precise barrier. Preview writable paths, private state, imports, protected inputs, peer directions, cost and missing prerequisites. Capture `origin` before the first writable launch. A folderless Draft needs no host clone. A bulk import proposes separate named IDs, not a blanket grant to future group members.
3. **Work**: `bay` in a binding, `bay open --id UUID` or Enter in Session Map uses the current pane. Show actual barrier/engine, mode, network, latest verified checkpoint and age and pending changes. Attach live without a second launch. Cold open activates only explicitly approved revisions and resumes exact native conversation and cwd. `omp --auto-approve` is a harness preference **inside** the boundary, not an operator permission. Manual shell, headless/no launch, one-shot argv and other tools remain valid. Never guess the latest conversation or replay a non-idempotent command after uncertain completion.
4. **Leave**: detach keeps a live run. [Stop](console.md#stop-a-draft-and-come-back) ends processes, not the Draft. Graceful Stop saves one verified workspace checkpoint by default, including empty and enabled idle stops. Reopen the persisted workspace without reseeding or reconciling automatically. [Resolve](checkpoints.md#resolve-conflicting-edits) reviews conflicts, including Keep both and Merge, before a directional transfer. **Save checkpoint** adds a point. **[Apply](checkpoints.md#apply-copy--host-folder)** writes selected changes from a Draft or its checkpoint into the approved local folder after review. It leaves the Draft intact and never pushes to Git. **Git push** approves a separate remote disclosure. **Back up** protects sessions, artifacts and history. **Restore** can extract to a new directory before touching live files. The picker should browse each operation without starting a guest.
5. **Delegate**: same-run descendants inherit the boundary. A separate disposable Bay is a new identity seeded with selected work, limited by the parent's ceiling, with no automatic home, history, grants or peer rights. Collect a reviewed patch, not shared writable state. Report expiry and cleanup. Current [sibling VMs](../reference/workflows.md) are operator-driven, not automatic cross-barrier delegation.

### Bare `bay` opens the configured workspace

**Shell first, agents opt-in.** Resolve the nearest registered folder binding, including from subdirectories. It selects the Bay's trusted `$BAY_HOME/workspaces/<uuid>/bay.toml`, not a launch script from the checkout. The same entry rules apply to `bay open --id UUID` and the console. A project cannot opt itself into running an agent or host command by changing a tracked file.

1. Reuse an existing terminal first. Reattach a detached shell **as it is**, including a manually started foreground program. If another client controls it, use the [join menu](console.md#joining-an-occupied-terminal). Never start another shell or agent just because the configuration changed.
2. When a new terminal is needed, use the Bay's explicit `[entry]`, otherwise its approved profile entry, otherwise `kind = "shell"`. An explicit shell replaces an inherited agent entry as a unit: do not inherit its argv, resume flags or exit policy. No installed tool, prior chat or repo type implies an agent preference.
3. With no shell override, use the selected environment's interactive shell: the guest account's configured shell in a VM, the image's configured interactive shell in a container, or the approved in-sandbox shell for a process barrier. Resolve and validate it **inside the boundary**, using the provider's declared default if the account defines none. Never inherit the launcher's `$SHELL` or run an image entrypoint as a guess. If a configured executable is missing or unusable, explain how to select an available shell; never fall through to the host. Show the effective executable, arguments, working directory and source in Preview. Revalidate on migration.
4. Start in the workspace at the saved valid in-environment directory or configured initial directory. Cold opening a shell does not reconstruct its process memory or automatically resume a manually launched harness. Running `omp --auto-approve --continue` by hand leaves conversation selection to OMP. Ctrl-C goes to the foreground application. Exiting a manually started program returns to its shell; exiting that shell ends the terminal, not the workspace. Explicit agent or command entries can instead request `on_exit = "shell"` to open the same resolved shell on normal program exit, never as fallback for a failed launch.

No entry block is needed for the ordinary shell default. To override a profile that launches an agent:

```toml
[entry]
kind = "shell"
cwd = "project:/"
# Optional explicit shell installed inside this environment:
# argv = ["/bin/zsh", "-i"]
```

Qualification: test a shell-only Bay without OMP installed, a guest default different from the host, an explicit shell overriding an agent profile, a missing shell, a detached shell with a foreground program, and a cold reopen after manual exit. Verify no host fallback, duplicate launch or implicit conversation selection. Today's microVM CLI uses a [fixed shell default or explicit guest argv](../getting-started.md#choose-what-starts), not yet this provider resolution scheme.

## Choosing a barrier and changing it

`auto` is a **planning request**, not a runtime fallback chain. Filter by required enforcement, then prefer low measured overhead on this host. Show all compatible candidates, the reason for each exclusion, concrete mounts, networking, resource behavior and unverified properties. Require operator approval of the resolved choice. Lock it. If unavailable later, fail closed and offer repair or explicit migration. Never silently choose `none`, relax the policy or replace missing state with a new clone.

| Candidate | Required realization details in the lock | Reject or disclose |
|---|---|---|
| Native, explicitly unconfined | Local program, cwd and operator confirmation; outside the confined selector | No vault, home or descendant protection. Session Map already labels local launches. |
| Process sandbox | Platform policy ABI, launcher and helper digests, allowed read roots, private state/temp, syscall and IPC restrictions, mediated egress | Shared kernel. Host dependencies can drift. Linux first; Seatbelt on macOS and WSL2 need independent evidence. |
| Rootless container | OCI digest and architecture, runtime, UID/GID mapping, read-only root, private volumes, capabilities and network adapter | Shares host kernel. No engine socket. Current Podman picker support is not a Bay provider. |
| Sandboxed container | OCI details plus userspace kernel version, platform, filesystem and syscall compatibility | No fallback to plain OCI. Test Rust, watchers, debuggers and terminal support. |
| MicroVM | Guest image/helper, runtime and firmware pins, CPU, RAM, disk geometry, volume format and transport | Existing Bay uses microsandbox with fixed ceilings and a private disk. A binding is not Live Mode. |
| Full VM | OS/base, machine type, hypervisor, devices, storage, services and resize capabilities | Explicit budget and boot cost. No claim of automatic RAM growth or live migration. |

Personal target: ordinary filesystem allocation and host scheduling, no per-session resource sizing, optional **aggregate** CPU/memory/task protection plus a separately enforceable storage reserve. No promise that freeing an allocation immediately shrinks RSS or that retained checkpoint blocks disappear on unlink. If this behavior is required, exclude fixed-size targets until the user explicitly revises the requirement. If a backend cannot guarantee a requested restriction, it is ineligible. Current microsandbox keeps its fixed [runtime rules](../reference/runtime.md).

### Proposed conversion workflow

The [portable workspace contract](portable-workspaces.md) specifies the provider capability checks, common manifest, storage strategies, quarantine and one-writer recovery rules. A WASM task can run inside the policy of a workspace but is not a sixth general-purpose Linux provider. [Compare migration routes](portable-workspaces.md#route-specific-decisions).


Use **Preview** in the UI and `--dry-run` (`-n`) on the command line. Show intended changes and exit without executing them. A preview is not authorization. Keep the existing `bay plan` command for inspecting the next open.

```sh
bay migrate --id "$id" --barrier microvm --dry-run
bay migrate --id "$id" --apply "$reviewed_plan"
```

Example: a process sandbox in Draft Mode needs a separate kernel for a new dependency. Show the exact target, compatible volumes, extra bytes, guest path mappings, tools to rebuild, conversation adapters, disabled permissions and whether rollback remains possible. Live Mode cannot silently become Draft Mode; offer that separate change if necessary. A move to a lighter boundary must explicitly name what protection disappears. Native → confined imports only selected files and reviewed session packs. Confined → native is a separate unconfined export/launch warning, never automatic execution.

Take a pre-migration checkpoint only when the [configured frequency](checkpoints.md#checkpoint-frequency) calls for one. Minimal saves before a graceful Stop, not separately for migration. Always require a verified cold migration backup, even under Manual. Stage without privileges, validate manifests and metadata, restore private home and supported session attachments, remap cwd and verify exact native IDs. Rehydrate compatible caches only; disclose exclusions, missing tools and metadata losses before consent. No live RAM, terminals, granted accounts or automatic re-execution. Fence the source, commit a single writer and update the picker by UUID. Before cutover the old workspace remains recoverable. After cutover, rollback first protects new edits and reconciles ownership. A split or uncertain handoff leaves both stopped. Same-host conversion and physical-machine move need separate drills. See [checkpoint and mode transitions](checkpoints.md#backup-fork-move-and-change-of-barrier).

## Configuration as a portable contract

Proposed host-only layout, outside every agent-writable path. A manually edited document expresses **requested** policy. It never changes a running grant by itself.

```text
$BAY_HOME/
  defaults.toml                        # personal preferences for new Bays
  profiles/<profile-id>/<revision>/profile.toml
  workspaces/<uuid>/bay.toml           # editable desired state
  workspaces/<uuid>/bay.lock           # verified, resolved deployment
  workspaces/<uuid>/history/           # immutable policy revisions and approvals log
  checkpoints/<uuid>/histories/<history-id>/<point-id>/manifest.json
  local/<uuid>/                       # physical bindings, device trust, account references
```

### Global and workspace overrides

**Proposed preference order, lowest to highest:** built-in defaults → personal `$BAY_HOME/defaults.toml` revision accepted at enrollment → reusable profiles in declared order → `$BAY_HOME/workspaces/<uuid>/bay.toml`. The last file contains identity, selected profiles and local differences, not a second copy of every preference. Each Draft has its own file even when several share a host shortcut. Select by immutable UUID, not repository name. Keep these files outside agent-writable folders. A checked-in template may be reviewed and imported, never automatically trusted or executed.

For example, in the **global file**:

```toml
schema = 1

[checkpoints]
frequency = "minimal"
retain = 3

[network]
mode = "balanced"
```

In **one workspace file**, add these sections to its identity and bindings, assuming no profile overrides these keys:

```toml
[checkpoints]
retain = 10

[network]
mode = "off"
```

This Bay still saves before graceful Stop, retains ten rolling points instead of three and runs offline. Another Bay can use different values. Merge tables by key; explicit `false` and allowed empty lists are real overrides. Lists replace rather than concatenate. Remove just `retain` to inherit the next lower accepted value; do not rewrite the global file. Reject unknown keys, contradictory required inputs and incomplete entry definitions. Never mix an old agent's argv or resume policy into a different entry kind.

**Edits and review.** Show requested, inherited, effective and active values alongside file, profile revision, reason for any restriction and restart requirements. A proposed `bay config explain checkpoints.retain` from a unique binding (or with `--id`) could show `10 · workspace → inherits 3 · defaults`. Preview reverting an override before committing it, particularly when it would expire history. Resolve frequency presets before explicit trigger overrides; surface inherited overrides that alter preset behavior.

**Existing Bays stay reproducible.** Snapshot the accepted defaults and their provenance in `bay.lock`. A global edit supplies defaults for new Bays; offer an explicit reviewed adoption of changes for existing ones, never a silent rewrite. Keep workspace overrides when rebasing defaults. A followed profile stages a diff under the usual per-Bay or explicitly grouped approval. A changed mode, barrier or root still requires migration or rebind. A stricter host security ceiling applies immediately regardless of pinned defaults. Preferences cannot add grants or bypass denies.

**Acceptance:** enroll two Drafts from one folder, change only one, remove the override, change global preferences and adopt them in one Bay. Verify the other lock and both identities remain unchanged. Exercise list clearing, explicit false, conflicting profiles, a denied network request and a retention reduction with cancellation. Restore on another machine without the original defaults file; recover the accepted preferences but require fresh local authority.

### Example: reuse reviewed settings

Proposed `rust-daily` profile, independent of the barrier:

```toml
schema = 1
[entry]
kind = "omp"
argv = ["omp", "--auto-approve"]
cwd = "project:/"
resume = "exact"
on_live = "attach"

[network]
mode = "balanced"
services = ["git:origin-read", "registry:cargo", "model:lab-chat"]
private_network = false

[files.editor]
source = "artifact:editor-v3"
target = "home:/.vimrc"
mode = "managed" # update the approved generation, detect private drift

[files.settings]
source = "artifact:omp-defaults-v2"
target = "home:/.omp/agent/config.yml"
mode = "seed"    # initialize once, preserve later private changes
```

Proposed `bay.toml` for one Bay. The UUID must match the registry and enclosing directory; edit the label via the rename transaction. `source` and `apply_target` illustrate local bindings; export symbolic slots, not machine-specific paths.

```toml
schema = 1
id = "7fe52cde-0919-45e6-9220-3c1c38a7d122"
name = "Defra experiments"
profiles = [{ id = "rust-daily", follow = "stable" }, { id = "team-style", pin = "v4" }]

[workspace]
mode = "copy"
seed = "copy"
source = "/projects/atlas"
apply_target = "/projects/atlas"
apply_paths = ["src/", "tests/"]

[barrier]
select = "auto"
require = ["project-only-writes", "private-home", "restricted-reads", "descendants", "mediated-egress"]

[resources]
allocation = "host-shared"
pool = "development"

[checkpoints]
frequency = "minimal"
retain = 3 # Protected and pinned points are extra. "all" disables the count limit.

[checkpoints.storage]
compression = "auto"
deduplication = "chunked"
max_storage = "unlimited"
allow_pinning = true

[lifecycle]
on_detach = "keep"
on_empty = "stop"
idle_shutdown_minutes = 0 # No time-based shutdown.

[updates]
approval = "per-bay"

[inputs.chat]
source = "account:lab-chat"
access = "use"
consumer = "workspace"
operation = "model.chat"
endpoint = "https://model.example.org/v1/chat/completions"
model = "demo-text"
ttl = "15m"
required = true
```

Use the alternative [Live and Draft configuration examples](checkpoints.md#host-configuration-proposed), [sealed file examples](protected-inputs.md#host-declaration-and-approval) and [peer rules](peer-channels.md) in the same per-Bay file. An absent peer block grants nothing. Never accept inline passwords, executable host hooks, implicit copies of a config directory or a secret-bearing environment dump.

### Resolution, edits and reproducibility

1. Validate version and types, forbid unknown/duplicate keys and recursive profile references, and reject missing pins, changed signatures, path aliases and conflicting destinations. Profiles use immutable versions with content hashes. Resolve `pin` exactly; `follow` stages updates from an approved signed channel. Global defaults apply only to new Bays, not retroactively. Record the full dependency graph.
2. Apply the [preference order](#global-and-workspace-overrides). Require explicit conflict resolution for competing tool definitions and file targets. For **rights**, intersect platform capabilities, host ceiling, workspace request, current human approvals, parent limits and recipient consent. Denies win. A template cannot authorize anything. A required capability outside this intersection blocks the launch rather than silently degrading it.
3. Preview the effective policy, provenance, current versus requested values, disclosure and restart needs. Bind approval to this exact revision, UUID and owner. Enforce host permissions outside the agent tree; don't trust a plain file hash beside an editable file. Keep the last committed revision and a monotonic revocation floor. Invalid edits block new launches; show that a live run remains on its committed policy. Tighten through the trusted controller immediately or stop affected runs; do not wait for a profile refresh to revoke authority. Widening, runtime changes, new channels and modified executable inputs require review. Detect profile and tracked file changes automatically; [Absorb](#absorbing-profile-and-file-updates) only approved updates on cold open, preserving conflicts. Future operator unlock/auth gates cover edit approval, launch and sensitive actions; never send unlock data to an agent.
4. `bay.lock` records schema and policy revisions, canonical resolved config, complete profile snapshots/digests, runtime pins and platform prerequisites, logical paths and approved mappings, file modes and digests, ciphertext inventory, command/argv, cwd, native adapter version, safety requirements and expected service/peer slots. Store actual OS paths, device bindings, private keys, secrets, consent and live leases separately. Reconcile requested vs actual on every cold open. No matching environment? Explain the diff and require an approved change.
5. **Backup levels:** a TOML file alone describes intent, not the bytes. Offer one encrypted **configuration kit** containing sanitized declarations, lock, exact profile revisions, approved normal files, opted-in sealed ciphertext, tool/image artifacts or verified offline references, policy history and a signed inventory. Report whether self-contained or which dependencies remain external. Never claim exact reconstruction from a mutable URL. A **full recovery kit** adds durable project and home volumes, local checkpoint history, attachments and compatible caches. Keep keys independently. Verify offline, restore into empty private staging with `off`, no grants and no peer links, then review local bindings and missing dependencies. No replay of stale policy or acquisition of another device's authority. A rebuild from a recipe alone is not recovery.
6. **Exchange evidence is not recovery authority.** An Apply operation ID in a saved checkpoint can identify an event, not reverse it. Keep host exchange receipts, original-folder identity, before-images and Undo rights local. Never restore these from full, incremental or group backups. Backup-bound Reset checks only portable contents. A separate optional encrypted audit export could attest to outcomes using redacted IDs, direction and counts, without paths, file contents, approvals or replay capability. Do not count that evidence as an Undo backup.

### Absorbing profile and file updates

**Detect automatically, approve separately in each Bay.** Following a profile or an individual configuration file means “tell me when it changes”, not “install the latest version”. This is the proposed behavior, not a change to [today’s profile commands](../getting-started.md). [Lifecycle defaults](console.md#idle-shutdown) preserve detached work and stop verified empty runtimes without a timer. [Checkpoints](checkpoints.md#what-is-saved-and-when) stay local: Beginning, manual saves and a pre-stop save by default. [Frequency presets](checkpoints.md#checkpoint-frequency) and retention are independent. Scheduled snapshots are opt-in.

1. Track only explicitly approved source bindings and destinations. Observe changes on the trusted host and reconcile content digests on open to catch missed events. Never scan home directories, expand a grant, wake a stopped Bay or follow a replacement link. Pinned versions stay pinned. A missing source is a warning, not an instruction to delete a file. `seed` files keep private edits; tracking later revisions requires an explicit opt-in.
2. **Settings → Updates** shows `Available`, `Approved for next start`, `Active`, `Conflict` or `Unavailable` per item. At the next interactive open, show the Bay, source, destination, old and new revision, changes and permissions. Offer **Absorb in this Bay** or **Later**. Declining, going offline or opening noninteractively leaves the previous approved version active if still authorized. Never block ordinary work merely for a pending update. If a required version is missing or revoked, refuse affected use. Do not interrupt an attached terminal to ask.
3. Approval binds the exact reviewed bytes and destination, Bay UUID, owner generation and policy. Stage and verify before the next cold entry. Never hot-reload into a running agent. If the file changes again, request a fresh review; if the local target diverged, preserve both and ask how to resolve it. Activation failure preserves the last good state and reports the reason. Show the actual active digest, not just the newest available one. Do not automatically checkpoint the project for changes to private settings.
4. **Optional group approval:** set `[updates] approval = "followers"` in each participating Bay or its reviewed reusable profile. This permits a separate **Approve for followers** action, not unattended installation. Show the specific profile or tracked file revision, exact eligible Bay IDs, destination mappings, exclusions and count before approval. Resolve membership on the trusted host at approval time; revalidate per recipient at activation. Never include future followers, another host, pinned or per-Bay recipients, unrelated changes or future revisions. A changed scope or conflicting file requires individual review. New permissions, executable inputs and secret access always require separate local approval. Revocations take effect immediately.

```sh
bay absorb --profile rust-daily --id "$id" --dry-run
bay absorb --file editor --id "$id" --dry-run
bay absorb --file editor --id "$id" --confirm "$individual_review"
bay absorb --file editor --followers "$first" "$second" --dry-run
bay absorb --file editor --followers "$first" "$second" --confirm "$selected_review"
```

These are proposals. `--file` is a tracked configuration ID, never an arbitrary path. Exactly one source kind per plan: profile, tracked file, or [host project paths](checkpoints.md#absorb-host-folder--draft). Group approval never imports project edits. Empty or ambiguous requests show eligible updates without writes. Example: one Vim update followed by three Bays prompts three times by default. If two opted into group approval, one explicit review can cover those two; the third still asks. Test mixed membership, a new follower, newer revisions, missed change events, stale approvals, local edits, noninteractive reopen and failure in one recipient without falsely marking the others.

## How to qualify a provider

A provider must demonstrate separately: eligibility/preflight; private launch and descendant enforcement; attach, stop and exact cold resume; profiles and revocation; workspace capture and recovery; peer and host transfer boundaries; and measured cost relative to native operation. Test a lost directory, stale plan, failed copy, duplicate label, interrupted rename, fork identity, unsupported migration, concurrent writes, full storage reserve, old policy replay, device loss and rollback with new edits. Use disposable fixtures and prove denial without real secrets. Keep the old provider for existing projects until migration and rollback pass. Priority: validated process launchers for everyday Linux use, recovery before writes in Live Mode, portable Draft state, then additional barriers and multi-host synchronization as each earns support. No fleet-count gate substitutes for these checks.
