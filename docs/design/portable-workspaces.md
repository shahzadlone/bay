# Portable workspaces and bounded tasks

**Approved design, not a release claim.** [Rust operator guide](../reference/rust.md) · [Qualification checklist](../acceptance.md#portable-workspace-qualification). This contract complements [workspace identity](workspace-contract.md), [checkpoint semantics](checkpoints.md), [peer channels](peer-channels.md) and [protected inputs](protected-inputs.md).

**Keep the work, replace the executor.** A Bay is a durable workspace, not a process, container, virtual disk or database row. Its barrier determines what the workload can reach. Mode determines which files it changes. Location determines which operator controls the writer. A task may run with *less* authority than its enclosing workspace. None of these choices silently changes another.

## Provider contract

Each provider supplies capabilities, controlled startup, observation, writer quiescence, verified export, inactive staging, import, independent validation, activation, fencing, shutdown and cleanup. Return explicit unsupported capabilities rather than emulating success. The controller owns consent and recovery; adapters cannot authorize themselves. Versions of helpers and formats must be negotiated before data disclosure. Every provider pair needs tests even though each provider only implements one import/export boundary.

| Provider | Execution boundary | What must be checked before switching |
| --- | --- | --- |
| Process | Bubblewrap, namespaces, mount policy, capabilities, syscall filtering and descendant supervision | Approved host tools and libraries; no ambient home, desktop, account or control sockets. |
| Rootless container | Approved OCI userspace with host kernel | Image digest and layout, user/group mappings, mounts, shell and tools. Bay’s experimental flat `/usr` is not arbitrary Docker support. |
| Sandboxed container | OCI userspace under gVisor’s Sentry | Pinned engine and sidecars, filesystem and syscall compatibility, debugger/build support, network and terminal probes. |
| MicroVM | Minimal virtual hardware and private guest kernel | Guest helper, image and firmware pins, KVM, disk geometry, memory, toolchain and secure import/export. |
| Full VM | Complete OS, machine type and virtual devices | Firmware, guest OS and agent, drivers, services, disks, device model, network controls and explicit resource budget. |

[Seccomp](https://docs.kernel.org/userspace-api/seccomp_filter.html) reduces allowed calls. It does not redirect paths, package user data, transfer processes or create a guest. A conventional container and a process sandbox can have different toolchains but still share kernel risk. Compare actual rights, not a universal ranking. Disclose RAM reservations, disk limits and added host services before confirmation. Do not infer elastic memory from sparse storage.

## Portable inventory

**Bay Workspace Format (BWF)** is the approved direction for a public, declarative, versioned workspace inventory. The [Source, Repository and Workspace profiles](workspace-interoperability.md#2-bwf-transfer-profiles-and-git-fidelity) define distinct fidelity promises. The complete inventory below applies to workspace recovery, not every source export. Reuse authenticated transfer and history primitives with explicit compatibility tests; no new archive codec, scripting language or permanent copy is required. A source's executable image is not the inventory.

The [programmable workspace contract](programmable-workspaces.md) extends this inventory to document-backed applications and independently scoped source, build, deployment, data and session snapshots. A representation change is not a barrier or mode change. Preserve distinct source, artifact, archive and receipt identities: [rebuilding the same source produced different bytes](programmable-workspace-lab.md#3-round-trip-a-bwf-inventory). The lab envelope is not a supported v1 format.

| Domain | Preserve or reconstruct | Exclude or reapprove |
| --- | --- | --- |
| Identity | UUID, name, owner lineage, generation, binding intent, mode, ancestry | Rebind machine-local paths explicitly. Name and directory are not identities. |
| Project | Current files, deletions, Git administration and index, staged/unstaged split, ignored and untracked work, valid links and executable bits | Reject escaping links, special devices, unapproved nested mounts and unsupported required metadata. Never silently flatten. |
| Home and applications | Private home within the approved scope, selected dotfiles, skills, conversation IDs, working directories, compatible versions, approved optional caches | No blanket host home, token databases, private keys, live sockets or ambient environment. Quarantine changed startup code. |
| History | Retained immutable manifests and objects, sequence, protected point, pins, retention settings, undo and migration receipts, authorized channel history | Re-encrypt for the approved destination. Keep sensitive records outside the workload. No implicit publication. |
| Recipe | Pinned base, shell, tool versions, plugin digests, profile revisions, entry argv, approved service requirements | Rebuild native dependencies for the target; never copy account grants, controller signing material or a running service. |
| Evidence | File sizes and digests, type, permissions, metadata requirements, volume mapping, protection domain, format and adapter versions | Treat all guest-supplied names and declarations as untrusted. Bound parsing, object counts, expansion, paths and output. |

Maintain `/work/repo`, `/home/dev` and private `/tmp` by default across Linux environments. Temporary data is not portable. Versioned session adapters map the selected native identifier and cwd only after compatibility checks. If a conversation cannot safely resume, preserve the original transcript and offer an explicit new conversation. Never guess the latest session. Process memory, open connections, unsaved buffers and kernel state are outside the cold contract.

**Live Mode — Original Workspace** requires consistent capture, explicit host binding and a provider that enforces the same host-write scope. A remote or isolated guest without that capability cannot silently become Draft. **Draft Mode — Copy Workspace** keeps current private edits separate from the host. A barrier change does not Apply, Absorb, push, clone afresh or reset history. Mode conversion always requires its own reviewed reconciliation.

## Transfer strategies

- **Remap** an existing volume only when provider isolation, ownership, metadata and policy are compatible. Show project bytes copied separately from verification, image downloads and backup costs. Remapping is not a zero-cost backup.
- **Incremental transfer** compares verified object digests within the same authorized protection domain. Revalidate the complete destination inventory, including prior objects and deletions. No cross-tenant deduplication oracle. Resume interrupted transfers by inventory, never by trusting a byte count.
- **Full transfer** stages all required objects when there is no compatible base. Prefer private guest volumes and a narrow authenticated host/guest stream. Treat guest data as untrusted; never execute it on the host. Do not attach an untrusted guest filesystem to the host kernel merely to inspect it.
- **Optional shared filesystem** (for example, virtio-fs) needs a separately approved host service, exact subtree access, identity mapping and consistency proofs. Never substitute a shared mount when private guest storage was required. Compatible disk attachment is also an optimization, not a universal conversion mechanism.

### Route-specific decisions

| From | Process target | Container target | gVisor target | MicroVM target | Full VM target |
| --- | --- | --- | --- | --- | --- |
| Process | Reopen | Remap, pin OCI | Remap, probe Sentry | Import private volume | Provision OS, import |
| Container | Review host tools | Reopen | Keep compatible image, replace executor | Rebuild from compatible layers | Reproduce recipe, not root filesystem |
| gVisor | Review shared-kernel exposure | Remove Sentry only after review | Reopen | Probe real guest kernel | Rebuild services and userspace |
| MicroVM | Export, quarantine | Export into pinned image | Export, probe syscall compatibility | Cold reopen | Rebuild guest, verify disks |
| Full VM | Inventory and replace OS services | Rebuild supported service recipe | Also test kernel compatibility | Reduce devices, verify drivers and budget | Cold reopen |

Same-class changes of image, platform or authority can still require migration. [QEMU machine-state migration](https://www.qemu.org/docs/master/devel/migration/main.html) and [Firecracker snapshots](https://github.com/firecracker-microvm/firecracker/blob/main/docs/snapshotting/snapshot-support.md) have runtime-specific constraints. Cross-provider memory continuation is a research topic, not the default UX.

## Cutover and recovery

For host-to-host moves, including a single Gentrix tab or an entire Space, apply the [workspace group and verified move contract](workspace-groups.md). Review shared writers as one dependency set. Distinguish the temporary source fence, verified independent backup, resumable staging, trusted readiness probe, ownership commit, actual session health and client navigation acknowledgment. Never retire source navigation on a byte count or a boot probe alone.

1. **Preview.** Resolve UUID, owner, generation, policy, destination capabilities and selected volumes without starting the destination. Show the proposed strategy, permission differences, tool/version conflicts, missing dependencies, disk reserve, application continuity, backup destination and recovery limits. Bind confirmation to that evidence. `--dry-run` is never authorization.
2. **Fence and capture.** Lock ownership, exclude all writers including extra terminals and managed workers, flush, stop and independently confirm quiescence. Refuse a racing source. Drain leases. Recheck the review. Verify retained history and make an independently recoverable encrypted cold backup of the reviewed current state before any optional migration checkpoint can prune older points. The backup is mandatory even at Manual frequency.
3. **Stage offline.** Provision a clean target without active grants or an independently writable identity. Reconstruct pinned dependencies. Validate actual type, size, path, permissions, links, digests, old receipts, compatibility and space. Exercise trusted provider probes, not project startup code. Do not replace a missing tool with a different version without approval.
4. **Review trust changes.** Compare real exposure on both sides, including changes to network, mounts, service access and kernel boundary. Quarantine new or altered hooks, shell startup, executable configuration, MCP definitions, skills and other autoloaders. A trusted baseline can be reapplied. Unknown provenance requires review, including after a restore. Preserve inert project data and explicitly mark a reduced set of runnable features. Fail if mandatory rights cannot be enforced. Require independent reauthorization of service routes and peers.
5. **Commit one writer.** Persist a transaction ID, prior and next generation digests, source fence, target evidence and receipt. Durably prevent old clients from activating the old generation before enabling the new writer. Publish the authoritative generation atomically. Sync files and containing directories. On retry, same operation and bytes are idempotent; mismatched evidence blocks.
6. **Recover.** Before cutover, discard incomplete staging and retain the old source if ownership is demonstrable. After cutover, complete the receipt and use the new generation. When evidence conflicts, block both writers pending reconciliation. Reverse migration includes new work; it is not a rewind. Keep the verified rollback archive according to policy. Cleanup only owned resources after verifying the destination.

## Bounded tasks

Keep barrier, harness and task runtime independent. A task can run in an existing workspace or inside a [disposable Trial](execution-and-trials.md#trials-disposable-work-from-a-known-point). Prefer the harness's own managed execution where available. A runtime package is a [pinned dependency](execution-and-trials.md#immutable-tools-and-mutable-work), not the project, and transferring it never transfers authority. See the [integration decisions](execution-and-trials.md#integration-order-and-stop-conditions) before adding an engine or evaluator.

**Implementation boundary:** the [data-only Rust preview](../reference/rust.md#run-a-data-only-task) uses a pinned helper with explicit input for stopped workspaces. The wider task and extension model below is a target, not permission to mount a workspace or launch arbitrary plugins.

A [Wasmtime](https://docs.wasmtime.dev/security) worker is a separate optional task boundary, not a sixth general workstation. Keep OMP, Pi, Gents, shells and arbitrary native builds on a compatible provider. Allow native tasks to request disposable process, container or VM workers through a typed broker without exposing a management socket. Deny arbitrary provider management, including nested delegation that widens the parent grant.

**Invocation contract:** pin the module digest, runtime and interface version; bind workspace UUID, approved revision, requester, operation, allowed input digests and output schema to a short-lived request. No default inheritance of directories, environment, account, stdio, clocks or network. Provide only declared imports, read-only input copies or file-specific operations, private scratch and typed results. A directory preopen is not a per-file rule. No native plugin loading inside the controller.

**Limits:** meter instruction fuel or epochs, linear memory, tables, instances, scratch space, input/output bytes, wall time, concurrent tasks and host calls. Bound compilation and cache cost. Host functions require deadlines and cancellation independent of fuel. Run the worker in a separately supervised, restricted process; a trap, timeout or unsupported limit aborts the job without installing partial results. These task limits are separate from the workspace's normal shared resource model.

**Uses:** dependency summaries and parsers; proposed retention policies, health checks and dashboard widgets; restricted peer data transformations; versioned application adapters. A worker can propose an action, never authorize or commit one. Keep filesystem enforcement, migration commit, secret resolution, grant issuance, peer release, checkpoint deletion and recovery decisions in trusted native code. No conversion is allowed to silently turn data into startup code.

**Output boundary:** treat results and logs as attacker-controlled. Validate schema, fields, encoding, size and destination independently; reject unsolicited paths or executable actions. Recheck revocation, expiry and both `none`/`in`/`out`/`both` policies before release. An allowed reader can encode its input into a valid response. Minimize inputs and inspect sensitive output rather than trusting a schema as a confidentiality guarantee. Audit only necessary metadata, never raw input or credentials.

## Distributed custody

The host journal and verified recovery objects remain usable without a database. DefraDB.rs may project approved, redacted observations, availability and transfer receipts per audience. PINC can transport approved records after denied reads, writes, sync history and metadata have been tested. Vera controls record access; it cannot authorize a filesystem action. Store bulk encrypted workspace objects separately. A catalog outage or stale projection must not manufacture a clean status, a grant or a second writer.

A destination requests a specific generation, receives only approved objects, verifies inactive staging and returns a signed readiness receipt. The source durably relinquishes its writer and issues a destination-bound ownership receipt. Activate exactly once after verifying identity, audience, generation and non-replay. Disconnected replicas cannot settle custody by last-write-wins. If the source cannot be fenced, refuse Move; an explicitly named independent **fork** from authorized recovery data gets a fresh identity, lineage and no inherited authority. Neither an eventual database merge nor a clock timeout proves exclusive ownership.
