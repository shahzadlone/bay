# Bay documentation

**Give an agent a project, not your home directory.** The first goal is one ordinary development session that cannot reach unrelated files and can recover its work. The broader platform grows from that path, not the other way around.

| I want to… | Start here |
|---|---|
| Know whether I can trust a build with my work | [Daily agent readiness](acceptance.md#daily-agent-readiness) and [what other same-user programs can still do](operator-boundaries.md) |
| Try the Linux Rust preview | [Separate kit, disposable project and private registry](reference/rust.md). Not an upgrade instruction. |
| Use the existing Go microVM release | [Getting started](getting-started.md) and [local release checks](release-check.md) |
| Continue development | [Ordered delivery queue](planning/README.md) → [first daily-use proof](planning/daily-agent.md) → [evidence](acceptance.md) |
| Understand the product | [README](../README.md), [decision register](design/workspace-contract.md#decision-register) |
| Find the approved behavior | [Implementation plan](../PLAN.md), [design index](design/README.md) and the topic map below |

**Read the labels:** a design describes intended behavior, a reference describes a specific implementation, and an experiment demonstrates only its recorded conditions. The [acceptance report](acceptance.md) includes both observations and outstanding tests. Never share a writable registry between the Rust preview and Go release. No example grants permission to use a personal account or real project for testing.

## Product contracts

| Area | Primary specification | Related decision or evidence |
|---|---|---|
| Entry, identity, configuration, profiles, mode and barrier | [Workspace contract](design/workspace-contract.md) | [Rust architecture and migration](design/practical-architecture.md) |
| Draft, Live, checkpoint history and host changes | [Checkpoint, Apply, Absorb, Resolve and undo](design/checkpoints.md) | [Crash and retention tests](acceptance.md#draft-lifecycle-and-crash-recovery) |
| Herdr, attachment, Git observations, shutdown | [Console](design/console.md) | Session Map is a separate optional picker |
| Files, broker, network, vault and grants | [Protected inputs](design/protected-inputs.md) | [Linux process comparison](design/process-pilot.md) |
| Five barriers, migration, transfer and WASM | [Portable workspaces](design/portable-workspaces.md) | [Portability evidence](acceptance.md#portable-workspace-qualification) |
| Gentrix tabs, Spaces and cross-host recovery | [Workspace groups and verified moves](design/workspace-groups.md) | [Verified-empty grace](design/console.md#verified-empty-grace-for-integrations) |
| Immutable tools, private client, Trials, Harbor and Gents evaluation | [Execution and Trials](design/execution-and-trials.md) | [Release gates](acceptance.md#workspace-and-trial-release-gates) |
| BWF, Git exchange, applications, authorization, search and deployment | [Eight interoperability decisions](design/workspace-interoperability.md) | [Programmable workspace and SDK design](design/programmable-workspaces.md) |
| Cross-Bay cooperation, ownership and replication | [Peer channels](design/peer-channels.md) | [Catalog design and transport](../PLAN.md#defradb-integration-and-independent-pinc-port) |

## Operator references and evidence

- **Rust preview:** [one command reference](reference/rust.md), including operational limits, recovery, process entry, the adapter, tools, runtimes and peer experiments. [Qualification report](acceptance.md#rust-preview-qualification-decision) ties measurements to particular builds.
- **Go release only:** [runtime and resources](reference/runtime.md), [guest tools and terminal](reference/guest.md), [profiles](reference/profiles.md), [network](reference/network.md), [Git checkpoints and workers](reference/workflows.md), [backup, fork and move](reference/transfer.md). A guest Git bundle is not the Rust filesystem timeline.
- **Experiments, not release support:** [Regolith](design/regolith.md), [Afterburner comparison](acceptance.md#afterburner-and-process-comparison), [ten component pilots](design/programmable-workspace-lab.md), [twelve stack studies](design/workspace-stack-lab.md), [resident prototype](../tools/programmable/README.md), [closed BWF profile](../tools/programmable/bwf/PROFILE.md), [Gents lab](../tools/gents/README.md) and [bounded WASM lab](../tools/bay-wasm/README.md).
- **Product vision:** [workspace decisions](design/workspace-contract.md), [console](design/console.md) and [programmable workspaces](design/workspace-interoperability.md).
- **Superseded context:** [early controls](design/bay-controls.md), [build proposal](design/bay-build-plan.md), [profile proposal](design/opus-profile-design.md), [elastic workspace comparison](design/elastic-workspaces.md), [Astra plan](planning/ASTRA.md), [Opus plan](planning/OPUS.md), [independent review](planning/OPUS-REVIEW.md) and [original consolidation](planning/DECISIONS.md). Keep these for rationale and compatibility, not execution order.

## Maintaining this map

**Publishing boundary:** keep technical contracts, operator instructions and acceptance evidence here. Use relative links inside Bay and organization-owned URLs for public Bay references. Do not link to personal repositories. README and operator illustrations live in `docs/media/`.

Publish interactive HTML guides only in the Notes repository under `artifacts/bay/`. Each guide must work offline as one file: inline styles, scripts and SVG, embed other media and reduced-motion stills, and test controls with networking disabled. Do not add a second copy or a redirect here.

For a new behavior, update one owning contract, assign it a [queue ID](planning/README.md), describe its negative and recovery cases, and add evidence when actually tested. Update the correct operator reference only when the feature exists. For a new guide, add a link here; preserve old paths and anchors. Keep raw logs, private fixtures and credentials out of public documentation. Use the [project working rules](../AGENTS.md) for repository operations.
