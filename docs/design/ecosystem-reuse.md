# Bay ecosystem reuse · twelve experiments

[Design map](README.md) · [Delivery queue](../planning/README.md) · [Approved interoperability decisions](workspace-interoperability.md) · [Daily qualification](../acceptance.md#daily-agent-readiness)

**2026-12-19 · research, not a release decision.** The question is where the next implementation belongs. A useful integration must preserve the standalone developer experience, not make ordinary `bay` depend on a model account, a registry service, a database or a managed runtime. The first release priority remains a confined and recoverable native session. An application running entirely inside Gents is a different, equally deliberate product path.

## Read the results

| # | Question | Lab record |
| --- | --- | --- |
| 1 | Can the lean Afterburner API, Burn CLI and Bay’s bounded Wasm helper do equivalent work? | [Runtime](reuse-runtime-lab.md) |
| 2 | What does a resident Thrust worker change relative to new processes? | [Runtime](reuse-runtime-lab.md) |
| 3 | Can Flow compose workspace automation without taking over workspace authority? | [Runtime](reuse-runtime-lab.md) |
| 4 | Does one application run in standalone Burn and Gents? | [Gents](reuse-gents-lab.md) |
| 5 | Can a typed caller use Gents source operations without a chat round trip? | [Gents](reuse-gents-lab.md) |
| 6 | Can managed JS read, propose a write and checkpoint through a scoped SDK? | [Managed operations](reuse-workspace-lab.md#6-can-a-managed-application-use-bay-without-access-to-the-controller) |
| 7 | Should native scoped database operations replace the catalog bridge? | [Data](reuse-data-lab.md) |
| 8 | When should the agent use lexical, structural or local semantic search? | [Retrieval](reuse-workspace-lab.md#8-which-search-should-an-agent-use) |
| 9 | What is delivered during disconnection, replay and reconciliation? | [Data](reuse-data-lab.md) · [Journal control](reuse-workspace-lab.md#9-independent-control-replay-and-release-are-different-operations) |
| 10 | Does a lost reply revive a delegated grant on restart? | [Withdrawal](reuse-workspace-lab.md#10-what-survives-withdrawal-and-a-supervisor-restart) |
| 11 | Can Gents delegate provisioning without outsourcing grading? | [Providers](reuse-gents-lab.md) |
| 12 | Can a new identity rebuild from a BWF envelope after removing the original nodes? | [Reconstruction](reuse-workspace-lab.md#12-can-a-third-node-reconstruct-the-application-after-the-author-is-gone) |

Each record identifies its fixture, actual execution path and limits. A CLI result cannot qualify an embedded runtime. A local data transfer cannot qualify a two-device move. A successful provider call cannot establish caller identity. These experiments are separate from the [previous twelve interoperability studies](workspace-stack-lab.md) and the [ten initial pilots](programmable-workspace-lab.md).

## Ownership and integration order

```mermaid
flowchart TD
    Terminal[Terminal or Herdr] --> Native[Bay native workspace]
    Native --> OS[Process, OCI, gVisor or private kernel]
    Agent[Gents agent] --> Source[Gents source, tests and installation]
    Source --> Engine[Embedded Afterburner]
    Engine --> Client[Scoped Bay requests]
    Native --> State[Bay identity, history, proposals and recovery]
    Client --> Review[Authenticated, revision-bound host decision]
    Review --> State
    Source --> DB[DefraDB document revisions]
    DB --> Auth[Document authorization and Vera]
    State --> Offer[Reviewed offer]
    Offer --> Transport[PINC]
    Transport --> Recipient[Recipient review, not automatic publication]
```

1. **Native first (D0–D6).** Keep the Linux Process path independent. Native Git, compilers and interactive processes need an OS boundary. Do not add a language runtime to every filesystem operation. Do not derive daily readiness from these integration tests.
2. **Reuse the execution owner (I1–I3).** If Gents is already installed and owns application execution, use its embedded engine, not a second Burn around it. For standalone managed packages prefer the smallest qualified Afterburner API. A failed managed request must not fall back to a native shell. Keep the data-only Wasmtime helper narrow until an alternative demonstrates the same input contract and limits.
3. **Keep the boundaries typed (I2–I4).** BWF describes what moves, not what may run. Use Gents for source identity, builds, verification and install. Bay binds scope, base revision, destination, requested operation and approval. Require a fresh receipt and an actual invocation on the destination before declaring a release healthy. The [source profile](../../tools/programmable/bwf/PROFILE.md) is not a Git archive, installed application or recovery kit. A version check separate from a write is insufficient under concurrent writers.
4. **Keep one authority per project (X1–X3).** Use the local journal for native Bay operations and the approved source provider for document projects. A database projection of native state is rebuildable. A transport acknowledgment, database merge or index hit is neither acceptance nor ownership. Preserve both proposals on disagreement, retest a merged candidate, then conditionally release it. Do not exchange reusable grants. Keep the distinction between local denial, pending withdrawal and verified provider confirmation visible.
5. **Do not duplicate adjacent tools.** Harbor and Gents own evaluation semantics. Bay provides isolated execution, evidence and cleanup. Gentrix owns navigation, not durable writer authority. Keep [Regolith deferred](regolith.md) until sustained transactional contention justifies its build and operational cost.

## Practical choices from the experiments

| Workload | First choice | Why not use it everywhere? |
| --- | --- | --- |
| Run a precompiled, approved `.afb` command | The bounded embedded Afterburner API | The CLI and embedded paths did not produce the same outcome for the low-budget test. The import-free Bay helper has a different ABI. |
| Run repeated managed operations | Reuse the existing Gents conversation or a lazily created Thrust worker | With populated caches 11 Thrust calls plus setup took 48.421 ms versus 738.775 ms for fresh CLI processes. Empty caches reversed the result. Do not prewarm one worker per saved Bay. |
| Compute a hook result | Flow with explicit input, output validation and a new grant per effect | Recomputing a proposal is safe only when the host decides what to publish. A module cache is not a durable workflow journal. |
| Find an exact JS declaration | Host-authorized syntax lookup | All eight declarations ranked first despite noisy comments. That grammar cannot answer a natural-language intent query. |
| Explore code by meaning | Optional local reranker on an approved corpus | In the plain mixed queries MiniLM and lexical retrieval both placed six of eight targets first. MiniLM recovered all eight within three results. Do not silently send code to an external model. |
| Execute a package on two consumers | Certify the exact bytes, input protocol and target together | One C package worked on both. Compiled JS worked on Gents but trapped on all four Burn invocations. “Built” is not “deployable”. |
| Inspect or export managed source | Typed, authenticated Gents operations | Small read-only queries and pack export worked without a model after fixture creation. Generic updates were refused. Exporting and rebuilding changed release metadata. |
| Run an evaluation node | Gents lifecycle plus a provider factory before path grants | Three server generations worked on each backend. Stock rc8 still cannot select the new provider. No full grading run was performed. |
| Query a large projection | Optional identity-scoped native DefraDB helper, if justified by the workload | Native and bridged queries agreed on 26 records, but only Bay detected a foreign event in its own sequence. The audience field alone did not isolate readers. Keep the signed journal. |
| Share one revision | Materialize a fresh immutable approved record | A filtered PINC transfer delivered earlier versions of a newly selected document. Removing the filter did not erase those versions. Reconciled source and tests also disagreed in both trials. |
| Continue with a new identity | Rebuild from pinned BWF source and separate runtime inputs | The new application worked, but its old receipt was not a new authorization. This does not transfer a live session, deployment or writer lease. |
| Withdraw a delegated permission | Immediate local denial and durable reconciliation of the exact binding | Local Vera evaluation after restart remained a local observation. Treat withdrawals as pending until an authoritative readback. |

The timings above compare different operating paths. They are not a reason to replace an OS sandbox with a managed engine, or benchmark scores to use for capacity planning. See each lab for setup costs and exclusions.

## Follow-up proposals, in order

1. **Gents source owner:** expose an authenticated consistent snapshot, conditional mutation using a content revision, and retrieval of the exact sealed artifact by receipt. Membership alone misses existing-file edits. The BWF rebuild in experiment 12 and the metadata change in experiment 5 used different build paths; do not promise reproducibility across them.
2. **Afterburner:** provide an explicit command input contract and equivalent resource-limit reporting in the CLI and embedded path. Qualify both against the same archive and inputs. Until then, no automatic substitution between runners.
3. **Gents evaluation:** add a general provider factory that knows guest and capture paths before provisioning, returns the existing lifecycle control and accounts for disposal on every exit. No Bay-specific grading logic.
4. **DefraDB and PINC:** keep the [existing two-ended approval rule](peer-channels.md). Show the exact revision set, not just a document name. Never opt a working document into replication to deliver a reviewed tip. If a future operation requests history, preview the complete ancestry and require separate approval. The local replay control includes ancestors by design; it is not a single-revision share. Revalidate source and tests together after every merge. Do not treat a replication predicate as ACP.

These are proposed interface changes and adoption conditions, not upstream commitments. No fork is warranted by these results. The distribution question below should be resolved before promising a bundled runtime.

## Before bundling or maintaining a fork

Prefer the public API, then an adapter. Where a reusable interface is missing, demonstrate the gap on a pinned upstream version and propose a small upstream change. A long-lived fork requires an owner, an upstream comparison, an update and compatibility budget, a way to return upstream and explicit project approval. Do not treat a local lab patch as a product dependency.

The [Gents rc8 pack manifest](https://github.com/gents-ai/gents/blob/56699e38c91eed831fa471f03804641462c07bdf/crates/gents-pack/Cargo.toml#L68-L74) selects Afterburner `3b05159f` with `afb-run-slim` and TypeScript. Bay targets Rust 1.85; the [pinned runtime workspace](https://github.com/afterburner-sh/afterburner/blob/3b05159f6945331919cc90e026759225fbb6d44e/Cargo.toml) targets 1.99. Isolate integration dependencies until toolchain and distribution choices are explicit.

The pinned [engine license](https://github.com/afterburner-sh/afterburner/blob/3b05159f6945331919cc90e026759225fbb6d44e/LICENSE) allows internal evaluation and describes specific personal and noncommercial use. It restricts certain hosted, commercial embedding and competing uses. The license names ten years; [the guide](https://github.com/afterburner-sh/afterburner/blob/3b05159f6945331919cc90e026759225fbb6d44e/LICENSING.md) describes four. The [Apache-2.0 archive crate](https://github.com/afterburner-sh/afterburner/blob/3b05159f6945331919cc90e026759225fbb6d44e/crates/afterburner-afb/Cargo.toml) depends on [workspace-licensed core](https://github.com/afterburner-sh/afterburner/blob/3b05159f6945331919cc90e026759225fbb6d44e/crates/afterburner-core/Cargo.toml). Ask the licensor for written clarification covering the intended distribution, including indirect embedding. This is an engineering dependency gate, not legal advice. Neither an external process nor a fork resolves it automatically. No paid service is required for the standalone path.
