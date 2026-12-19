# Upstream improvements for programmable workspaces and reviewed sharing

Track five workstreams across four repositories here in Bay. The goal is to let an agent edit, test and share an approved application without handing it the host filesystem or publishing its private history. [Twelve experiments and reproduction notes](https://github.com/sourcenetwork/bay/blob/main/docs/design/ecosystem-reuse.md) establish the baseline. Results refer to those pins, not necessarily current upstream HEAD.

**Approved direction:** use public APIs first, then thin adapters and general upstream contributions. Bay's owner has confirmed Afterburner permissions. No fork is requested. Keep native Process + Draft + OMP independent of these integrations. These proposals do not change daily-use qualification.

## 1. [Gents](https://github.com/gents-ai/gents) — consistent workspace and release API · highest priority

[Experiment 5](https://github.com/sourcenetwork/bay/blob/main/docs/design/reuse-gents-lab.md): a typed client inspected and exported an existing workspace without chat. Generic writes were correctly refused. Membership did not track every content edit. Rebuilding changed manifest metadata and artifact identity despite identical JS. A receipt must identify what actually ran.

- [ ] Propose an authenticated, versioned snapshot API: workspace and owner identity, content revision, files, digests and matching receipts from one consistent read. Bind pagination to that revision. Report unsupported binary, oversized or incomplete results explicitly.
- [ ] Add owner-mediated conditional edit, test and build against an expected revision. Return a conflict on drift and a durable result on retry. Do not expose raw database mutation or internal scratch paths.
- [ ] Fetch the exact sealed artifact by authorized receipt. Distinguish source, archive bytes, pack content and plugin digests. Keep install preview, confirmation, invocation and rollback separate.
- [ ] Prove two competing edits cannot silently overwrite one another. Test edits without membership changes, expired access between pages, unrelated receipts, lost replies and missing artifacts. Run a restored plugin and compare outputs. A rebuild with changed metadata needs fresh approval.

## 2. [Afterburner](https://github.com/afterburner-sh/afterburner) — invocation and resource contracts · highest priority

[Experiments 1–3](https://github.com/sourcenetwork/bay/blob/main/docs/design/reuse-runtime-lab.md) and [4](https://github.com/sourcenetwork/bay/blob/main/docs/design/reuse-gents-lab.md): identical C bytes passed four vectors on both consumers. Compiled JS passed in Gents but trapped in Burn. A 10-unit fuel request exhausted the embedded call while the CLI returned the result. Confirm on the current release before proposing changes.

- [ ] Specify entry point, target, input transport (argv, stdin or typed value), encoding, output and error contract. Distinguish WASI commands, QuickJS plugins and Thrust functions. Reject unsupported combinations before invocation.
- [ ] Expose effective fuel, memory and timeout limits in CLI and embedded results. Reject unsupported requested limits instead of silently accepting them. Test each independently; only the fuel discrepancy was observed.
- [ ] Run matched byte-identical fixtures across supported consumers. Include empty input, malformed input, cancellation and a successful next call. Record exact versions, hashes, outcomes and effective budgets.
- [ ] Measure cold and warm Thrust separately. Reuse workers lazily with explicit invalidation, fresh authorization and shutdown. Flow computes proposals; Bay approves and journals effects. No fallback to a host shell.

## 3. [Gents evaluation runner](https://github.com/gents-ai/gents/tree/main/crates/gents-eval) — provider factory · high priority

[Experiment 11](https://github.com/sourcenetwork/bay/blob/main/docs/design/reuse-gents-lab.md): one prototype drove three generations each of a local server and a Bay Trial. Stock rc8 did not accept the provider. This was not a graded evaluation.

- [ ] Extend the existing lifecycle interface with provider selection **before** provisioning. Resolve guest home, tool root and separate host capture path before grants. Reject unsupported placement or pooling before starting anything.
- [ ] Return readiness, identity, current endpoint, restart and cancellation controls, exit outcome and disposal evidence. Gents retains signing, subjects, stages and grading. Bay owns isolated provisioning and cleanup.
- [ ] Run the same deterministic graded cell on the existing and external providers. Compare evidence and grades. Repeat forced exit, graceful restart, cancelled startup and live drop. Require stable identity, updated endpoints, preserved fixture and no remaining Trial or orphan. Retire the private patch once the upstream path covers it.

## 4. [DefraDB.rs](https://github.com/sourcenetwork/defradb.rs) — scoped data and publication · medium priority

[Experiments 7 and 9](https://github.com/sourcenetwork/bay/blob/main/docs/design/reuse-data-lab.md): native and bridge reads agreed on 26 journal records. A query predicate did not isolate audiences. Both disconnected runs converged to source and tests that disagreed.

- [ ] Qualify existing caller-scoped transactions before requesting new APIs. Bind identity and authorization to reads, writes and search. Keep the native Bay journal authoritative for local operations. Compare discard, duplicate batch, missing ordinal, stale projection, extra event and offline behavior.
- [ ] Publish approved content into fresh immutable audience-specific records. Keep private revisions outside that dataset. Verify document authorization separately from selection filters. Test authorized and unrelated readers, including after access changes.
- [ ] Preserve competing proposals. Validate the exact reconciled source and tests together, then conditionally release against the reviewed base. Repeat the two valid edits that merged into a failing pair. Neither convergence nor an index hit permits release.

## 5. [PINC](https://github.com/sourcenetwork/pinc) with DefraDB — bounded delivery · medium priority

[Experiment 9 and local replay control](https://github.com/sourcenetwork/bay/blob/main/docs/design/reuse-workspace-lab.md#9-independent-control-replay-and-release-are-different-operations): selecting a working document through DefraDB replication also delivered earlier drafts. Disconnect did not erase them. This is a publication design constraint, not evidence of a transport bug.

- [ ] Prefer DefraDB's PINC integration. Only request transport changes for a demonstrated missing primitive. Bay owns selection, approval and import. Default to **one selected revision**. Offer specified ancestors or complete approved workspace history only after separate review of the exact set, size and recipient.
- [ ] Require compatible send and receive policy at both ends. Bind retries to the same operation, endpoints, payload and policy. Distinguish queued, partial, delivered, accepted and released. A changed direction invalidates the old approval. Never imply that revocation recalls delivered bytes.
- [ ] Repeat with two isolated peers and a fresh recipient. Verify excluded drafts are absent from history as well as current reads. Exercise one-way, offline and bidirectional exchange, dropped replies, duplicate delivery, partial transfer and narrower permissions on reconnect. Never include credentials, conversations or unrelated checkpoints implicitly.

## Completion and ownership

Bay integration maintainers: start with 1 and 2 in parallel, then 3. Establish the publication contract in 4 before extending transport in 5. For each section, link the upstream discussion or PR here, note the maintainer response, record tested revisions and attach sanitized positive and negative results. Close a section when a released interface or existing API passes its Bay checks, or document why it is deferred and what remains disabled. A prototype alone is not completion.

If upstream cannot accommodate a requirement, compare an adapter with a fork, including ownership, compatibility tests, maintenance cost and an exit plan. Discuss with the project owner before committing to a fork.