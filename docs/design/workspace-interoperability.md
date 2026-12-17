# Workspace interoperability: eight approved decisions

**Approved for implementation.** This is a product contract, not a list of available commands. [Operator guide](../reference/rust.md) · [Programmable workspaces](programmable-workspaces.md) · [Twelve experiments](workspace-stack-lab.md) · [Delivery order](../../PLAN.md#programmable-workspaces-alongside-native-bay)

A developer can start in a Git folder, let a Gents agent work on a private revision without a checkout, review the result in an IDE and deploy a compatible application. An agent can also start with documents and export to Git for the first time. Neither route requires making the other representation authoritative. Standalone `bay` must still open a shell or configured harness, save, restore and recover without Gents, Afterburner, a database, an account or a paid service.

Bay owns workspace identity, selectable state, snapshots, reconciliation, the scoped SDK and verification across boundaries. Reuse Git for repository semantics, Gents for application documents, installation and wiring, Afterburner for supported execution targets, DefraDB for document storage and queries, native ACP and configured Vera for authorization, and PINC for peer transport. Do not build a second compiler, database, registry, identity provider or agent harness. The local Bay journal remains authoritative for local operations; a catalog entry cannot take ownership of a workspace.

```mermaid
flowchart LR
    Git[Git or native files] --> Candidate[Private revision]
    Docs[Gents documents] --> Candidate
    Candidate --> Snapshot[Scoped checkpoint]
    Candidate --> Review[Review exact changes]
    Review --> Apply[Conditional update of original]
    Review --> Build[Build selected target]
    Build --> Verify[Independent tests]
    Verify --> Install[Approved destination install]
    Install --> Check[Verify actual invocation]
    Snapshot --> Peer[Authorized peer copy]
    Peer --> Candidate
```

## 1. Two first-class authoring paths

**A workspace is not a directory.** Bind its durable UUID and lineage to one authoritative representation at a time. Record the adapter, provider-local identifier and revision, content manifest digest, current generation, original binding and last agreed base. Names are labels. An issuer-scoped Gents document ID, a Git ref and a local path are not interchangeable with the UUID. Changing storage never silently changes the barrier, mode, custody or grants.

- **Filesystem:** keep the ordinary Git, editor, shell and native toolchain path. Live Mode — Original Workspace writes directly to the approved original. Draft Mode — Copy Workspace keeps edits private until Apply. Existing checkpoint safety applies to both.
- **Documents:** use Gents' authorized source header, files, tests and receipts directly. Start with managed JS plugins, then qualify TS and other kinds separately. A compatible application must support create, inspect, edit, test, preview, install by separate approval, invoke, restart and export without an application checkout in the agent's working directory. Service data and temporary compiler storage may still exist. Do not promise filesystem-free infrastructure.
- **Hybrid:** materialize a specific revision into a private Draft for tools that need files. Keep the base outside agent control. No automatic second writer. **Absorb** brings changes from the named original into the Draft; **Apply** sends reviewed Draft changes to that original; **Resolve** reconciles conflicting paths against the common base. Show both endpoints, additions, edits, deletions, excluded metadata and conflicts. An export to a new destination is not Apply. Direct Live editing of documents requires adapter-specific transaction and recovery qualification.

Use the same typed operations and review payloads in the CLI, console and delegated package. Do not expose an administrative socket to a script. If a required operation cannot be represented, explain the limitation and offer an explicit export or separate Draft. Never materialize a host checkout or run native commands as a hidden fallback.

## 2. BWF transfer profiles and Git fidelity

A **transfer profile** describes what must survive, not an execution permission or a reusable settings profile. The Bay Workspace Format (BWF) is the versioned inventory. A Git bundle, encrypted backup, Gents pack and `.afb` have different jobs. Show the profile, source revision, scope, destination, estimated bytes, missing dependencies and exclusions before transfer. Require a deliberate choice when the requested destination cannot preserve state. Never downgrade silently.

| Profile | Required fidelity | Not implied |
|---|---|---|
| **Source** | Selected source revision, application kind/spec, directory or document paths, exact contents, tests, declared requirements and any required file semantics. Historical evidence is labeled separately. | Git ancestry, index, unselected working files, installation, a runnable binary or local approval. |
| **Repository** | Git object format, selected refs and symbolic HEAD, all reachable objects including merge parents and annotated tags, committed tree and Git modes. Show exactly which refs and history will travel. | Staged, unstaged, ignored or untracked work. Not applicable to a document-only project until a Git export is explicitly created. |
| **Workspace** | Current authoritative revision plus selected recoverable working state. For a Git project include Repository, index-only objects, index entries and working tree separately. Preserve deletions, modes, symlink targets, staged/unstaged split and selected untracked/ignored files. For documents preserve header, file revisions, pending edits and base. Include selected history, settings, home or session scopes only under explicit coverage. | Entire host home, secret material, ambient accounts, live grants, open connections, unsaved process memory or automatic writer transfer. |

Default application interchange is Source. Workspace recovery must not substitute Source. Do not erase Git history when exporting back to an existing repository: name the target ref and compare its expected old object ID. Exporting a document tree into a new index does not create historical commits. Git push, ref publication and signing are separate decisions. Disable unreviewed hooks and filters during import. Do not transport local Git configuration wholesale. Review historic blobs and author metadata, not just visible files.

Use exact bytes and types, including empty and binary blobs. Check raw byte paths, collisions on the destination, escaping links, file modes and object IDs before activation. Explicitly report unsupported LFS payloads, submodule content, shallow or missing objects, conflicted index stages and platform metadata. Preserve pointers as pointers only when that is the selected scope. Refuse any unsupported required state. The [two-file JS profile](../../tools/programmable/bwf/PROFILE.md) is a closed experiment, **not** a generic Source, Repository or Workspace implementation.

**Acceptance:** repeat [experiments 3 and 4](workspace-stack-lab.md#3-git--bwf--git). Compare refs, parent order, tree, index, status, staged and unstaged binary diffs and independently enumerated path bytes/modes. A clean `git fsck` alone is insufficient. Test missing objects, tampering and rejection without overwriting an existing destination. Require independent readers and fixed compatibility vectors before declaring a stable wire version.

## 3. Explicit Afterburner target and Gents delivery

Select a task and entry point from a revision, not an entire repository by assumption. Discover compatibility without executing project hooks. Report the target, toolchain and runtime versions, host ABI, input/output contract, dependency closure, asset and network needs, requested rights and unresolved requirements. An unknown prerequisite is not support. A native, OCI or hybrid alternative needs separate selection and appropriate confinement. Afterburner is not a sixth machine barrier.

| Stage | Required evidence before advancing |
|---|---|
| Build | Pinned source and recipe, toolchain and dependency digests, target and actual output members. Reject a source-only fallback when compilation was requested, including zero-exit fallback. |
| Verify | Independently supplied distinguishing inputs, expected output channel and values, resource and capability checks on the exact candidate. Record failures as well as successes. |
| Package | Preserve the exact artifact digest separately from the enclosing pack digest. Use Gents' declared manifest, assets and runtime requirements. Check licensing and redistribution before bundling. |
| Deploy | Name the destination and current installed revision. Preview grants, dependencies, changed selections and rollback requirements. Bind approval to the destination, exact package, policy and expected previous state. Recheck before installation. |
| Run and promote | Verify an actual invocation of the installed candidate on the destination before promotion. Use a private staging destination or an approved side-effect-free probe. If unavailable, report installed but unverified, not healthy. Wiring, migrations and promotion need separate consent. |

These stages describe semantics, not promised CLI spellings. Support both a Gents source build and a compatible externally built `.afb` inside a Gents pack. Do not equate an archive extension with an ABI. Preserve exact previous bytes for byte-level rollback; a rebuild is a new candidate even when its source matches. [Experiments 1–2](workspace-stack-lab.md#2-what-gents-can-install-and-actually-execute) require checks for missing imports, wrong pack pin, a valid but non-runnable package, and successful external and embedded builds. No arbitrary language or repository compatibility claim follows from a scaffold.

## 4. Immutable proposals and conditional publication

An agent edits a private working state. Submitting a proposal freezes a complete candidate: workspace and proposal IDs, parent/base revision, author and issuer, path/type/content manifest including deletions, spec and dependency references, requested effects and selected test evidence. New edits create a new proposal. Keep verification receipts addressable by candidate digest, verifier, test inputs, policy and target; never mutate the candidate to attach a new outcome.

1. Compare the base, proposed and current authoritative revisions. Keep both before-images. Show an explicit three-way diff. Do not use row order, the newest timestamp or a replicated field winner as release selection.
2. Merge disjoint changes only when semantics are representable. Resolve overlaps by choosing a side, retaining both under distinct names where valid, or editing a merge. Delete/modify, binary and spec conflicts require explicit resolution. A merged tree is a **new** candidate.
3. Rerun independent tests against the exact resulting tree and recipe. Candidate-supplied tests are useful but cannot be the sole promotion evidence. Never let a Trial approve its own import.
4. Bind review to candidate, requested action, expected destination revision/generation, policy revision and expiry. Commit only if the expected revision is still current **in the write transaction**. If the adapter cannot do that, offer a patch or new ID, not an unattended overwrite. On conflict, retain both candidates and require fresh review.
5. Persist an operation ID and input digest. After lost acknowledgment, look up the receipt before retrying. Reject reuse with different input. An uncertain external effect must remain visibly uncertain until reconciled.

**Regression case:** [experiment 9](workspace-stack-lab.md#9-concurrent-agents-editing-the-same-document) produced `x*2+1` paired with expected `6` for input `2` from two individually valid proposals. The combined result `5` must block promotion. Test disjoint line edits within one string, intervening writers and duplicate publication too.

## 5. Composite checkpoints and scoped restoration

Extend the [checkpoint contract](checkpoints.md), do not replace its protected baseline, retention, event labels or undo rules. A checkpoint records a point in time; a proposal is a candidate for change; a release selects an approved candidate. One can reference another without granting permission. A transfer profile chooses what to carry; it is not a substitute for snapshot consistency.

For each selected scope record provider, stable object/revision, digest, capture time, required vs optional, availability, exclusions and dependencies. Distinguish source and Git state, build outputs, deployment pins and wiring, database schema and data, and selected session context. Capture settings by non-secret revision reference. Keep large objects by verified reference only when availability and retention are guaranteed for the promised recovery period.

- **Capture:** pin revisions or quiesce the relevant writers. Stage and verify objects before publishing one immutable manifest. Bind it to parent, workspace, coverage and consistency evidence. A common cut needs authoritative snapshot support or coordinated fencing; two matching content hashes do not prove no intervening change. If only distinct revision markers are available, label the snapshot non-simultaneous. Refuse a requested consistent cut if it cannot be proven.
- **Interruption:** distinguish staged bytes, committed manifest, uncertain external effect and cleanup pending. Do not advance the protected point for an incomplete capture. Retain recoverable working edits. Reconcile operations before collecting unreferenced objects; preserve pins and active readers.
- **Restore:** preview exact scope and excluded state. Restore source without installing or rolling back data. Require verified bytes or a separately reviewed rebuild for artifacts. Reapprove deployment and wiring on the target. Data recovery requires compatible schema, backup, migration and undo strategy. Restore selected sessions through versioned adapters without reviving credentials or active leases. Recheck the current target before committing and keep the rollback receipt.

**Acceptance:** reproduce [experiment 8](workspace-stack-lab.md#8-cross-store-snapshot-consistency) with unchanged inputs, install-only change, edit, edit-and-revert, disconnect before publication and a lost reply. Also test actual recovery from retained checkpoint objects after removing staging, missing dependencies, restart during publication and [deployment rollback](workspace-stack-lab.md#10-deployment-and-rollback). A successful local checkpoint verification does not prove that another store was captured.

## 6. Native ACP and tracked delegation

Authenticate the invoking developer, node, agent or application. Distinguish author, builder, verifier, approver and runtime principal. A DID supplied in a request is not identity proof. Use DefraDB node and document access controls and configured Vera policies. Bay narrows the result to the intersection of host, workspace, caller, parent grant and task limits. A database permission alone cannot authorize a host effect.

Record the issuer, verified subject, parent grant, audience, workspace, revision, allowed operations and paths, byte/time limits, policy revision, expiry and revocation state. A child may only narrow permissions. Default to no redelegation. Existing-document edit, creation, grant administration, Apply, deployment and peer publication are separate rights. Expose scoped handles, not database credentials, host paths or admin transport.

On expiry or revocation, deny new effects and recheck at commit. Track descendants; invalidate the affected chain at the Bay boundary and explicitly reconcile downstream grants with providers. Do not claim provider-wide revocation until acknowledged. Preserve unrelated independent grants. If current authority cannot be established offline, withhold protected remote actions; local work already independently authorized can continue. Previously delivered plaintext cannot be recalled.

**Acceptance:** repeat [experiment 6](workspace-stack-lab.md#6-acp-delegation) across supported native and network routes. Test independent principals, read-only review, edit without create, revoked parent and descendant, in-flight revocation and a disconnected peer. Check errors, affected IDs/count and resulting revision, not HTTP status alone. Test replay, changed requests and expiry. External Vera support requires separate end-to-end evidence.

## 7. Permission-aware code intelligence

Offer exact and token-aware lookup offline, then language-aware declarations and references, optional semantic retrieval and explicit historical search. Prefer definitions for implementation questions. Preserve filename, range, revision and provenance. Label stale or partial indexes; do not present a text match as resolved symbol identity. Cross-workspace queries require explicit scope and current rights to each source.

The [local policy library](../../tools/programmable/policy/src/search.rs) distinguishes JavaScript named function declarations (`JsFunction`) from direct calls (`JsCall`). It parses one verified `.js`, `.mjs` or `.cjs` document of at most 64 KiB with Tree-sitter, without executing the source. It rejects parse errors and returns at most 128 byte ranges after rechecking permission. A call by spelling is not a resolved reference: aliases, methods, arrow bindings and shadowing need separate analysis. No parser results are cached or sent to a model.

Filter by authenticated principal, audience, workspace, revision and path **before** exposing counts, ranks, snippets, IDs or embeddings. Bind derived chunks to source digest, location, model and chunker versions. Update changed files incrementally; invalidate on edits, deletion, revocation and policy changes. Do not replicate derived indexes or send text to remote models by default. Check historic access separately. Revalidate at use time; a cached snippet cannot authorize an edit.

When the protected query cannot use an index, use a bounded authorized scan or explain unavailability. Never remove filters to improve latency. Compare exact, token, structural, semantic and combined methods on the same permitted corpus with labeled queries, Hit@1/3, latency, memory, index costs, execution plans and revocation checks. [Experiment 7](workspace-stack-lab.md#7-authorized-code-search-versus-traditional-search) used token counts, not learned semantic embeddings. Qualify real codebases and local learned models before promising better relevance.

## 8. Replication is not release approval

PINC transports authorized data. Apply the [peer channel contract](peer-channels.md) in both directions: none, inbound, outbound or both. Approve participants, content scope, purpose and retention independently. Receiving a proposal never grants rights to execute, install, Apply, transfer custody or replicate it onward.

Show local work, disconnection, replay progress, convergence, unresolved proposals, verification, approval and publication separately. Offline writers retain their base and a durable outbox of independent proposals, not competing leases on one authoritative writer. Respect intentional disconnects. On authorized reconnect, recheck policy, reconcile missing objects and receipts idempotently, and compare revision coverage and digests, not only row counts or connectivity. Require explicit review and fresh verification for a new combined result. A fork gets a new UUID; a custody move needs old-writer fencing and independent destination validation.

**Acceptance:** repeat [experiment 11](workspace-stack-lab.md#11-offline-development-reconnect-and-reconciliation) with both operation orders, paused vs deliberately disconnected peers, duplicate delivery, changed permissions, interrupted replay and restart. Test durable outbox recovery on two physical machines before claiming cross-device handoff. A transport block is not durable access revocation. A converged projection is not a published release.

## Implementation order and handoff

These are milestones **within** the optional track: P0 → I2, P1 → I3, P2 → I4, P3 → X3 in the [delivery queue](../planning/README.md). They do not displace D0–D6. An integration used earlier must already meet the safety requirements of that use.

Keep each stage independently usable and removable. Use synthetic data and private registries; publish release evidence separately from design.

| Stage | Deliverable | Gate to advance |
|---|---|---|
| P0: shared contracts | Typed Rust revision, profile, proposal, scope, authorization and receipt boundaries. Git capture/restore fixtures and target discovery. | Independent readers agree on valid and invalid inputs; no authority transfer; native Bay still works without integrations. |
| P1: local vertical slice | Gents document authoring and delegated SDK, Source export and reviewed Git materialization, local Afterburner compilation and Gents install, checkpoint and rollback. | Repeat [the supervised journey](workspace-stack-lab.md#12-one-end-to-end-source-network-demonstration) through supported interfaces. Add negative controls for mismatched pins, stale writers, missing dependencies, denied effects and crash recovery. |
| P2: full fidelity and intelligence | Repository and Workspace round trips, multi-store restoration, tracked grants across providers, hybrid search and wider runtime matrix. | Match dirty state and retained history, show scoped restore, enforce revocation and measure authorized search. Each target qualifies independently. |
| P3: distributed operation | Authorized outbox, PINC replay, reconciliation, verified promotion and separately approved custody moves. | Two-device recovery, policy changes, no duplicate effects, retained competing revisions and writer fencing. |

The first usable slice must enforce its own authorization, consistency and recovery requirements; later stages extend coverage, not permission to bypass checks. Unsupported features must be reported explicitly. The experiments establish feasibility, not readiness to advertise these interfaces.
