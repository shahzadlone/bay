# Programmable workspaces

**Approved design, not a shipped SDK.** [Ten experiments and their limits](programmable-workspace-lab.md) · [Available Rust commands](../reference/rust.md) · [Portable workspace contract](portable-workspaces.md) · [Execution and Trials](execution-and-trials.md)

A developer can enter a folder with `bay`, start a shell or OMP and recover work without a database, agent framework, JavaScript engine, account or paid service. An agent should also be able to create, inspect, test and propose changes to a workspace without opening a shell. Both paths should use the same identity, history and approval rules.

**Try the [resident JS prototype](../../tools/programmable/README.md).** It connects the [Rust BWF source profile](../../tools/programmable/bwf/PROFILE.md) to real Gents builds on two local identities. One recipient conversation drives four embedded Afterburner calls with host-checked Bay operations between them. This implements a fixed application, not the full SDK below.

[Eight approved interoperability decisions](workspace-interoperability.md) govern the filesystem and document paths, Git profiles, Afterburner deployment and release boundaries. The [twelve follow-up experiments](workspace-stack-lab.md) are evidence, not additions to the supported CLI.

## Two integration directions

```mermaid
flowchart TD
  CLI[CLI and console] --> Core[Trusted Bay operations]
  Core --> Barrier[Process, container or VM provider]
  Barrier --> G[Gents node]
  G --> A[Embedded Afterburner]
  A --> JS[Delegated workspace package]
  JS --> Gate[Scoped requests only]
  Gate --> Core
  Core --> History[Manifests, history and receipts]
  Core --> Adapter[Reviewed document adapter]
  Adapter --> Source[Gents source operations]
  Adapter --> Search[Optional DefraDB retrieval]
```

- **Afterburner inside Bay:** launch a confined Gents node. Let it own embedded execution, plugin compilation, tests, verified builds, installation, registration and wiring. Do not put a second Burn around Gents. A separately approved managed adapter can serve other harnesses. Keep the small data-only Wasmtime task route independent.
- **Bay inside Afterburner:** give a script an optional JavaScript/TypeScript package for delegated workspace operations. The package is a client, not another copy of the administrative controller. It may return requests to a trusted supervisor; it never receives a controller socket, arbitrary host paths or database credentials. The standalone Burn message pilot is not an embedded Gents binding.
- **Bay without either:** retain the Rust library, CLI and private versioned client. Native compilers, shells, services and existing harnesses need an appropriate OS boundary. A fully managed app may do all its work through granted runtime calls; that does not establish isolation for arbitrary native descendants. No sixth barrier or silent native fallback.

Reuse Afterburner's programmable runtime and Gents' [source tool](https://github.com/gents-ai/gents/blob/98d2582cba4d4c0d81717733f86bbf68dbc2fbd2/crates/gents-tools/src/builtin/self_config/command/source/help.rs#L17-L39). Do not create a second compiler, tool registry, pack format, installer or agent harness. Verify redistribution and embedding terms, version pinning, platform support and costs before bundling any runtime or model. Optional local use is not permission to redistribute.

## BWF: specification, state and evidence

**Bay Workspace Format** is the public interoperability target, not an executable language, a replacement archive codec or a promise of live process migration. The current `bay.workspace.v1` comparison record, an encrypted Bay backup, a Gents pack and an `.afb` are different objects. None alone is the proposed complete interchange format. The [existing inventory rules](portable-workspaces.md#portable-inventory) still apply to native projects.

| Part | Preserve | Never infer |
| --- | --- | --- |
| Specification | Version, required and optional features, application kind, source adapter, task names, runtime requirements, requested capabilities | Permission, automatic entry or permission to run a build hook |
| Current state | UUID and lineage, owner reference, committed generation, authoritative representation, source revision, changed and deleted objects | A matching name, path or source digest identifies the owner |
| Recipe | Toolchain and runtime ABI, dependency and base digests, compatible targets, named tasks and test inputs | A recipe reproduced exactly the same bytes |
| Snapshot | Immutable ordered manifest, coverage, parents, content digests, consistency point and exclusions | Open handles, unsaved buffers, running memory, active grants or a deployment backup |
| Artifacts | Type, length, content digest, compiler and target, archive digest and dependency references | A source digest selects a unique artifact or permits execution |
| Evidence | Issuing node, source revision, build and test receipt IDs, tested inputs, outcome, exact artifact and installation references | Copied receipts establish local verification, authorization or comprehensive correctness |
| Policy and lineage | Capability requests and non-secret policy revision references; fork, Trial, migration and reconciliation ancestry | Destination grants, private keys, token databases, broker secrets or recovered revocations |

**Encoding before v1:** define canonical byte fixtures and independent readers for normalized relative paths, binary and empty files, line endings, deletion, ordering, metadata, duplicate fields, unknown features, malformed lengths and digest mismatch. Reject unrepresentable required metadata, collisions, escaping links and unsupported majors before publishing. Bound input size, object count, nesting and expanded size. Preserve content bytes exactly; never normalize a source file because its container is JSON. Bind the reviewed envelope to a trusted digest or authenticated transfer; a hash supplied alongside untrusted bytes is not provenance. Keep large objects by verified reference with an explicit availability check. No new archive or second permanent copy is required.

A move preserves identity only with verified custody transfer and old-writer fencing. A fork gets a new identity and Beginning. A source document ID is namespaced to its issuer, not the Bay UUID. Preserve foreign evidence as historical references, separately from destination receipts. Missing or incompatible evidence requires rebuilding or an explicit unavailable result, never synthetic success.

## Representation is independent of mode and barrier

| Representation | Authority and use | Tradeoff |
| --- | --- | --- |
| Filesystem | Ordinary Git and native projects, staged and untracked edits, IDEs | Must retain filesystem semantics and enforce the selected roots |
| Documents | A Gents source header, files by path and tests on a node | Excellent for controlled programmatic edits; not a POSIX tree |
| Hybrid | One authoritative revision plus an explicitly materialized working copy | Requires a recorded base, conflict handling and a reviewed return path |
| Immutable artifact | Pinned verified outputs for distribution or evaluation | No mutable source implied; create a separate writable layer for edits |

**Live Mode — Original Workspace** continues to mean direct edits to the approved original. **Draft Mode — Copy Workspace** keeps changes private. Do not label a materialized document Draft as Live or infer host write access from a document grant. Reserve a direct document-edit mode for an adapter with explicit native transactional and recovery semantics. Check representation, runtime, barrier, location and mode compatibility separately; show unsupported combinations rather than silently converting them.

For [Gents programmable workspaces](https://github.com/gents-ai/gents/pull/4773), map `plugin` to executable source and tests, `page` to UI source and assets, `view` to a saved query and schema dependencies, and `lens` to a data transformation and its forward/inverse requirements. Start with JS plugins only. Never run a page, install a plugin, execute a view against private collections or migrate records just because a file was imported. Reuse existing Gents documents and receipts rather than mirroring them into a second writable catalog.

## Developer and agent workflow

1. **Read a consistent source.** Fetch the header, kind, spec, tags, source digest, file inventory and chosen receipts through the authorized node API. Validate each path, size and hash. Pin a revision or recheck the complete set before accepting it. Changes during capture require a retry or a visible conflict.
2. **Materialize.** Record the base digest and destination generation outside agent control. Transfer selected bytes to an offline Draft, checkpoint Beginning and show exactly what was excluded. A developer can open their IDE or commit the tree to Git. No token, node home or inferred push rights accompany it.
3. **Experiment.** Fork checkpoint-derived Trials with selected inputs and fresh homes. Test candidate bytes against independently controlled fixtures. Keep candidate-generated tests separate from the verifier. Report exactly which cases ran. A green build is scoped evidence, not proof of semantic equivalence.
4. **Review.** Display the diff, selected result digest, target, source revision, deployment effects and requested grants. An import changes only the Draft. A Trial cannot approve itself. Any changed input, result, destination generation, policy or expiry invalidates the plan.
5. **Reconcile explicitly.** Absorb brings approved upstream changes into the Draft; Apply sends reviewed changes to the explicitly named original. For document adapters, require the destination and direction in the preview. Compare base, local and current upstream per path, including deletions and spec changes. Resolve conflicting paths by choosing a side, retaining both where representable or editing a merge. Preserve both before-images. No background bidirectional rewriting. A separate conditional commit must validate the expected revision atomically; if unavailable offer a patch or new source ID, not an unattended overwrite. The pilot only used sequential checks.
6. **Rebuild and decide separately.** Ask Gents to build and test the new source, obtain its receipt, preview installation and submit only the matching locally authorized digest. Installation, wiring to an agent, data migration, Git push and peer publication each have distinct effects. None is implied by Apply. If a response is lost, reconcile the operation ID and receipts before retrying.

## Snapshot coverage and rollback

Show included and excluded scopes during capture, transfer, restore and preview. **Default application interchange is source only**, with selected evidence references for context. Preserve the existing workspace recovery and checkpoint retention rules. A source-only snapshot must never be described as a complete node backup.

| Scope | Restore behavior |
| --- | --- |
| Source | Restore the chosen header, spec, files, tests and deletions. Mark previous build current only if the upstream verifies it; otherwise rebuild. Do not touch installed outputs. |
| Build | Verify exact artifact and archive digests, dependencies and receipt provenance. Missing bytes mean rebuild or unavailable, never reuse an approval for different bytes. |
| Deployment | Show installed references, wiring, configuration differences and change impact. Require new destination-specific review and grants. Never reinstall on source restore. |
| Data | Require an approved consistent database revision, schema, migration and rollback strategy. A view or lens is not a backup of the data it reads. No automatic production rollback. |
| Session | Include only selected conversation state and resumable context through a versioned adapter. No credentials, active leases, running process memory or inherited account access. |

For combined snapshots require a common consistency point or explicitly separate revision markers. Refuse a required scope that cannot be captured. After interruption distinguish unpublished staging, committed data, an uncertain external effect and pending cleanup. A database transaction alone cannot atomically move files and install a pack.

## Delegated SDK and dispatch

Keep the [administrative API](execution-and-trials.md#one-execution-interface) private. A delegated package exposes **handles to existing rights**, not an arbitrary CLI string. Example shape only, not an available npm package:

```js
const base = await workspace.checkpoint({ label: "before edit" });
const trial = await workspace.trial({ from: base, inputs: ["src", "tests"] });
const source = await trial.files.read("src/main.js");
await trial.files.write("result.js", transform(source));
const result = await trial.tasks.run("test");
if (result.verified) await trial.proposeChanges(["result.js"]);
else await trial.discard();
```

| API family | Delegation boundary |
| --- | --- |
| Workspace, capabilities | Show only the active workspace and allowed operations. No global discovery or permission escalation. |
| Files, diff, history, checkpoints | Scope root, paths, read/write direction, byte count, generation and retention budget. A checkpoint request cannot delete history or move the protected baseline. |
| Trials, tasks, artifacts | Only approved recipes, explicit inputs, bounded execution and selected validated outputs. No arbitrary host commands, automatic promotion or new grants. |
| Search, channels, receipts | Require current content rights, peer direction and audience; redact private evidence. No bypass through embeddings, logs or artifact references. |

Bind each request to a short-lived caller, workspace UUID, revision, operation ID, scope and limits. The effective grant is the intersection of host, workspace, caller and task policy. Recheck at commit, reject replays with changed input and recover duplicate receipts without rerunning effects. Check cancellation, revocation and expiry between calls. Use bounded authenticated framing and separate result data from logs; no secrets in argv. Prefer an already resident engine or one bounded invocation over one cold process per request. Benchmark it before adopting a persistent service. Unsupported runtime, ABI, network, resource or input restrictions mean refusal, not native passthrough. A `.afb` recipe reference is subject to the same review as any executable.

## Search and collaboration

Offer exact text first, optional syntax/symbol lookup second, semantic retrieval and combined ranking only where available. Keep literal search offline. Use local embeddings by default when semantic search is enabled; require explicit approval before sending content to any remote model. Store derived chunks by owner, workspace, audience, immutable revision, path, byte range, content digest, model and chunker version. Rebuild embeddings on changes. Keep them private and out of portable backups by default.

Use DefraDB's existing document and query facilities when appropriate, not a duplicate application database. A caller needs both node access and document-level access plus Bay's workspace, revision, path and audience checks. Apply policy **before** returning ranks, snippets, identifiers or counts. Validate the current source digest and rights again before use. Deny stale, deleted or revoked content even when a cache or an old embedding still exists. Explicit checkpoint search must identify that checkpoint and require historical access. Treat GraphQL errors as failures even under HTTP 200. Bound scans and return an explicit unavailable state rather than dropping filters to use an index. A caller-supplied ID list is not authorization.

Peer search and replication require separately approved [channel directions](peer-channels.md), named participants, Vera authorization where configured and PINC transport where qualified. A source transfer does not opt into vector replication or grant the recipient access to other workspaces. Keep the [Regolith decision](regolith.md) unchanged: no mandatory metadata service for native Bay.

## Implementation order and release gates

| Priority | Work | Evidence needed beyond the pilot |
| --- | --- | --- |
| P0 | Typed Rust operations, BWF profiles, proposal and grant boundaries, Gents kind mapping, Git fixtures and build discovery | Native Bay stays independent. Two readers agree on valid and invalid inventories, source consistency and no authority transfer. |
| P1 | Scoped JS/TS binding, checkout-free documents, private Source materialization, explicit local `.afb` build and Gents deployment | Real SDK, atomic conflict refusal, independent verification of the installed candidate, rollback, restart-safe replay and cleanup. |
| P2 | Full Git fidelity, composite snapshots, tracked ACP grants, authorized hybrid search and wider runtime dispatch | Binary/multi-file round trips, separate deployment/data/session tests, explain plans at realistic size, revocation races, index rebuild and purge. |
| P3 | Durable peer proposals, replay, reconciliation and independent release review | Two physical devices, interrupted transfer, verified destination, policy changes, revoked sender, duplicate effects and old-writer fencing. No scheduling based on a same-host fork. |

Apply the [detailed gates](workspace-interoperability.md#implementation-order-and-handoff) at each stage. Check licensing, ABI, policy and actual execution for every supported runtime, including the first local target.

Keep the [daily developer path](../../PLAN.md#delivery-order-for-the-practical-track) independent of these integrations. Every adapter must be removable without losing authoritative files, history or the ability to recover locally.
