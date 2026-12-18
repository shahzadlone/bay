# Workspace groups and verified moves

**Approved product contract, not a shipped API.** [Delivery order](../planning/README.md) · [Provider and custody contract](portable-workspaces.md) · [Host execution interface](execution-and-trials.md#one-execution-interface) · [Current Rust support](../reference/rust.md)

A developer should be able to move one project or a whole Gentrix Space from a laptop to a desktop without losing uncommitted work, starting a second writer or removing the only usable route back. The transferable unit is durable workspace state, not a live process image. A file copy, a working VM boot and a restored agent conversation are three different claims.

## Boundaries and vocabulary

| Owner | Responsibility | Not evidence of |
|---|---|---|
| Gentrix or another trusted client | Tab/Space identity, layout, selection, recoverable close, navigation archive and user presentation | Filesystem authority or transfer completion |
| Bay host controller | Workspace UUIDs, inventory and permitted dependencies, quiescence, history, backup, transfer, custody and runtime evidence | Restoration of arbitrary client UI or in-memory processes |
| Entry adapter | Verify the expected shell or native conversation, branch, working directory and required attachments | Permission to guess a missing conversation or resend an uncertain turn |
| Optional collaboration services | Authorized discovery, transport and filtered observations | Authority to move, start a writer, disclose a credential or delete a source |

A **workspace group** is a named selection of workspace UUIDs with a stable group ID and membership revision. It supports coordinated inspection, backup, recovery and move. It is neither a new barrier nor a common filesystem or security principal. Each member keeps its own policy, history and identity. A group may be temporary for one operation. Membership alone grants no access. Bay must also work without Gentrix.

A **move** transfers the existing identities and exclusive write authority. A **fork** creates independent IDs, lineage and no inherited grants. An **attach** changes the client, not custody. A **barrier change** rebuilds the execution environment. A client must not substitute any one for another because the requested operation is unavailable.

## One tab versus a complete Space

1. Gentrix snapshots its selection revision and associates each tab with a stable Bay ID, the desired terminal or logical entry and the intended result: reopen, remain stopped or explicitly omit. Pass opaque correlation IDs, not a serialized UI tree or unrestricted shell commands. Preserve the layout locally until destination navigation is verified.
2. Resolve membership by UUID, not name, cwd, PID or tab index. Several tabs may refer to one Bay. Transfer it once, retain each distinct view and conversation mapping, and do not start a second agent for a duplicate view. A request to move only one view of a shared workspace must explain the effect on the other views. Offer attach, an explicit fork, a reviewed expanded move or cancel.
3. Inventory non-Bay tabs, unmanaged services, external mounts and unavailable entry adapters. Gentrix must surface them before approval. Either provide a separately qualified migration path, explicitly narrow the selection and keep the omitted items at source, or refuse. A subset is not a successful whole-Space move.
4. For every member, compute the dependency closure below. Ask again if membership, source state, effective policy, target capabilities, selected sessions or shared ownership changes. A group cannot silently widen an approved file scope or move an unrelated project.
5. A complete move needs one consistent ownership decision over all required members. Initially require one source authority and one destination authority covering the whole closure. Reject unsupported cross-controller groups. Independent moves are permitted only as explicitly separate operations with independent results, never presented as an atomic Space move.

**Example.** A Space has an Atlas editor, an Atlas OMP terminal and a Review shell. There are three views but two workspaces. Both use a pinned compiler; transfer its approved bytes once. If Review also writes a data volume used by a fourth workspace outside the selection, stop at review. Include and authorize the additional writer, isolate a deliberate independent copy if the application supports it, or reject the move. A new label cannot make shared data independent.

## Inventory and safety review

The trusted host returns a policy-filtered graph with stable member and resource IDs, dependency edges, access mode, ownership, volume generation, capture strategy and target mapping. Avoid exposing unrelated tenant paths, account names or content hashes to unauthorized clients. Recheck the actual mounted objects, not just path strings. Report unknowns explicitly.

| Input | Required review and preservation |
|---|---|
| Git worktree | Record HEAD, refs, index including staged-only objects, unstaged edits, deletions, untracked and approved ignored bytes, executable bits, links, conflicts and local-only commits. Report upstream status and freshness; unknown is not clean. Inspect linked worktrees, external Git directories, submodules and LFS availability; refuse unsupported dependencies. No automatic fetch, stash, commit, push or reset. |
| Plain files and private state | Inventory all authorized roots, empty directories, binary data, relevant metadata, link targets, private home, local configuration, notes, selected session history and attachments. Report excluded paths and volatile state. A non-Git folder gets the same recovery protection as a repository. |
| Live and Draft | Preserve the actual writable state, not the folder binding. A Draft must not Apply on move. For Live, prove external writers are excluded and review the actual destination original, collision handling and host binding. If the target cannot reproduce the mode, require a separate reviewed conversion or refuse. |
| Shared writable volumes | Identify all writers, including detached jobs, other groups and outside applications. Require a common fence and consistent capture. Preserve sharing and ordering on the target; never split or merge volumes by accident. Unknown writers, unsupported snapshot semantics or unresolved aliases block the operation. |
| Tools and environments | Pin provider, guest helper, ABI, OS, image and tool digests. Reuse only trusted immutable matches. Identify missing platform dependencies, incompatible shells, unsupported devices and reconstructible caches. Preserve mutable tools unless excluded deliberately. |
| History and policy | Preserve protected and pinned points, retained manifests, comparison bases, undo and migration receipts, selected communication history and approved profile revisions. Show pending changes and missing keys. Do not copy live routes, sockets, agent credentials, machine-local approvals or old writer authority. |

Show logical bytes, unique bytes, verified reusable bytes, missing bytes, peak staging and independent backup requirements separately. Check allocated space, inode reserve, quotas and target headroom. Never count a reflink on the same failed disk as an independent backup. Show which sessions cannot survive cold reopening, the downtime boundary, permission differences and the last reversible step. Review startup hooks, plugins, MCP definitions and service requirements; no project code runs during discovery. Bind confirmation to this plan and the exact destination. A preview is never permission.

## Handoff protocol

```mermaid
sequenceDiagram
    participant C as Gentrix
    participant S as Source Bay
    participant D as Destination Bay
    C->>S: Select tabs or Space, preview closure, approve
    S->>S: Fence writers, flush, verify independent cold backup
    S->>D: Transfer approved missing objects to inactive staging
    D->>D: Verify state and run isolated trusted probes
    D-->>S: Signed readiness for this staged generation
    S->>S: Durably relinquish source writer set
    S->>D: Destination-bound ownership receipt
    D->>D: Activate once, open requested entries and verify
    D-->>C: Member health and group receipt
    C->>C: Verify target navigation, archive source views
```

1. **Prepare and fence.** Acquire member and shared-resource locks in deterministic order. Prevent new writers, automatic stops, handoffs and retention changes. Drain grants and leases, flush and quiesce all writers, then revalidate the reviewed inputs. A temporary fence is not permanent retirement. If the approved inventory changed, return to review. Never infer quiescence from an empty tab strip.
2. **Back up before pruning.** Produce an independently recoverable encrypted cold backup covering all approved current state, shared data and the reviewed retained history **before** a migration checkpoint or retention action can expire anything. Verify integrity and recoverability with separately controlled key material and record the backup receipt. This is mandatory even under Manual. A missing key, partial backup or failed verification blocks cutover; never delete older saves to make a failed transfer fit.
3. **Stage without custody.** Transfer the sealed manifest and verified missing objects. Restore into an inactive destination without current grants, bindings or a writable project identity. Verify actual reconstructed roots, permissions, digests, toolchain, history and dependency mappings. Test the target provider with a trusted disposable probe, isolated scratch state and no project startup code, private agent sessions or service side effects. A guest boot alone is insufficient. Obtain a destination readiness receipt for the exact staged generation. A changed target, expired evidence or failed mandatory capability requires revalidation before commit.
4. **Commit exactly one owner.** Verify current authorizations and readiness. Under the ownership lock, durably retire the source writer set and record the destination-bound commit before allowing the receipt to leave. A single journal decision covers all required members and shared writers. On destination, validate the committed set, publish one authoritative generation and reject stale clients before permitting writes. A failure may leave zero writers, never two. This does not require simultaneous process starts or assume atomic network delivery.
5. **Prove the actual result.** Only after commit, activate under the approved target policy and open the requested entries. Verify every required workspace and logical session, collect health evidence and report failures individually. A deliberately stopped member is checked for recoverability and must remain stopped. Native cold resume must not silently open another conversation, submit a prompt, restart an uncertain tool call or discard dirty files. A fresh terminal is a new PTY, not continuity of unsaved shell memory.
6. **Finish navigation separately.** Gentrix reconciles the exact selection revision, restores the destination layout and confirms required tabs are reachable. Only then archive the corresponding source navigation. While fenced, keep the source visible as read-only transfer/recovery state. Failure to restore the layout is a UI recovery issue, not permission to reopen the old writer. Retain source data and the independent backup according to policy; permanent removal is a separate explicit operation. Never delete data on a progress counter, timeout or lost client.

## Resumable transfer contract

Use the [private host API](execution-and-trials.md#one-execution-interface), not a workspace-mounted controller. The names below describe operation semantics, not new CLI flags or a frozen wire format. Negotiate capabilities and version first. The controller, not a terminal connection, owns the transaction.

| Operation | Required result and retry behavior |
|---|---|
| Inspect / preview | Return the authorized graph, unsupported items, policy differences, estimates, expected member outcomes, plan digest and preconditions. No target start, ownership change or pruning. |
| Begin / inspect transfer | Allocate a durable transfer ID and bind it to the reviewed operation, group revision, source and target identities, generations and policy. After capture pin an immutable manifest digest and backup receipt. Repeated identical requests return the same operation; changed parameters under the same key conflict. |
| Inventory / progress | Return counts and bytes by member and shared object, phase, verified totals, retryable and blocked errors, active limits and an event cursor. A reconnect requests the authoritative snapshot plus events since its cursor. A gap requires a new snapshot, not replay of work. |
| Pause / resume | Pause at a safe object boundary and persist verified progress. Acknowledge the actual paused state, not a queued request. Resume the same manifest and target after rechecking authority, capacity and evidence. A pause is not a source unlock or cancellation. Never pause halfway through a custody decision. |
| Cancel / recover | Before commit, invalidate staging authority, release only owned reservations and restore the source only with proof it still owns the generation. After commit, return the committed outcome and repair options, not an apparent cancellation. Repeated recovery cannot create another writer. |
| Inspect receipts / finish | Verify readiness, custody and health independently. Provide per-member failures and next action even after the client or either host restarts. An archive acknowledgment never doubles as a delete request. |

- Use existing content-addressed objects or bounded chunks for large files. Authenticate the manifest, encrypt transport and staging, verify each object by digest and length before durable acknowledgment, then verify the reconstructed tree. Reuse only authorized, locally verified objects from the same permissible trust domain. Do not expose a global object-existence oracle. Keep sensitive manifests private.
- Report distinct logical, unique, reused, received-on-wire and durably verified byte counts. For a fixed manifest, **missing = unique required − distinct verified**, including verified reuse exactly once. Partial chunks and retransmissions do not advance verified progress. A zero-byte transfer still requires validation and custody. If a recheck finds corruption, invalidate the object, report the correction and fetch it again. Full progress is not a healthy workspace.
- Support bounded concurrency, backpressure, transfer bandwidth limits and pause across client disconnects and controller restarts. Fetch missing chunks only. Recheck the pinned source generation, destination key, authorization, quota and manifest on resume. A changed source cannot be appended to an old transfer. To resume editing before commit, explicitly abort, release the fence safely and create a new plan. Previously verified objects are reusable only after a fresh authorization check.
- Clean abandoned staging under explicit retention rules, keeping required pins, backups, ownership records and uncertain transactions. Expiry may stop data movement, never grant a writer. No transfer should depend on a paid service, a database or Gentrix remaining open.

## Evidence and failure handling

Bind the signed evidence chain to format version, issuer and audience, operation ID, group revision, exact member set, resource and manifest digests, prior/next generations, policy revision and destination identity. Each receipt references its predecessor. The host verifies authenticity, scope, freshness and non-replay; a UI assertion is not a receipt. Redact paths, tokens, prompts and unauthorized membership information from client-facing summaries.

| Evidence | Permits | Does not permit |
|---|---|---|
| Independent backup verified | Proceed with staging and approved retention steps | Drop source data or activate the destination |
| Destination ready | Consider ownership commit for that exact staging | Start a real project writer or report restored sessions |
| Ownership committed | Activate once on the named destination | Mark the move healthy, discard source navigation or reuse source grants |
| Destination healthy | Report the actual runtime and session outcomes for the committed generation | Delete the source or assert Gentrix restored its UI |
| Client layout acknowledged | Archive only the matching source views after all required health checks pass | Change custody or purge the backup |

Health evidence distinguishes required, optional and intentionally stopped members. For each required entry report provider and run epoch, root verification, expected cwd, tool and shell readiness, selected harness identity and branch, attachment availability, active policy and required route availability. Require a trusted responsiveness or attach probe where supported. Explicitly label missing, degraded, unsupported, stale and pending observations. Optional omissions must have been reviewed in advance. A failed member prevents whole-group success. Refresh evidence if the generation, selection or live run changes before archiving.

**Before commit:** failed backup, destination rejection or transfer interruption leaves the source authoritative but possibly paused. Resume or abandon staging safely. **After commit:** source bytes remain fenced. Repair forward, including replay of the exact committed receipt after lost acknowledgment, or perform a newly reviewed reverse move that backs up and incorporates every new target write. Never restore an old snapshot as a shortcut to regain custody. **Ambiguous evidence:** block both writers until reconciliation. A timeout, catalog update, restored old backup or disconnected client cannot settle ownership.

## Optional distributed services

Keep bulk encrypted content and recovery objects in Bay's storage and the durable custody decision in trusted host journals. DefraDB may project audience-specific inventories, availability and receipts. PINC may transport approved records or negotiated transfer traffic; ACP and configured Vera govern authorized access, not filesystem activation. Recheck local scope at both ends and after revocation. No global discovery of private projects, raw keys or unapproved search data. A stale projection, partition or last-write-wins merge must not change the writer. Afterburner may perform bounded checks, never approve its own result or replace the trusted host probe.

## Delivery and qualification

Design the IDs, graph, receipt chain and failure states early. Expose only negotiated capabilities, and do not displace the [daily agent gate](../planning/daily-agent.md). Test with synthetic roots, disposable accounts and independently measured source and destination state. Record the build, provider pair, failure injection point, active writer count, exact recovered bytes and remaining limitations in [acceptance](../acceptance.md).

| Gate | Proof required before advertising the capability |
|---|---|
| W4 · lifecycle | Exercise the [verified-empty grace](console.md#verified-empty-grace-for-integrations) independently of recoverable close, detach, idle shutdown and transfer holds. |
| W7 · host contract | Two tabs on one Bay, multiple Bays per Space, stale selection, unauthorized member, missing dependency and shared external writer. No silent partial moves. Repeat IDs, mismatched digests, forged or stale receipts and client restart must preserve the decision. |
| R1 · transfer and restore | Dirty Git plus a plain directory, ignored files and private notes. Test empty, one-chunk and multi-chunk objects, a shared dependency, duplicate delivery, corrupted bytes, missing keys, disk exhaustion and bandwidth limits. Interrupt at 83% and restart both controllers. Verify only missing bytes are requested. Restore independently without source or caches and extract retained history. |
| R3 · coordinated cutover | Test a trusted probe failure, policy change, crashes before and after each durable ownership boundary, lost acknowledgments, partial startup, wrong conversation, missing permission and layout failure. No early source archive. At most one writer per resource throughout. Exercise reverse migration after a new target edit and a stopped member that must never boot into user work. |
| X3 · physical custody | Repeat on two independently controlled devices with real disconnects, controller restart, revoked identity, stale projection, replay and conflicting receipts. Demonstrate authorized recovery without a catalog. Two guests on one host remain a rehearsal, not this qualification. |
