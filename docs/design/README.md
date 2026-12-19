# Bay design

[All documentation](../README.md) · [Implementation queue](../planning/README.md) · [First daily-use proof](../planning/daily-agent.md) · [Readiness](../acceptance.md#daily-agent-readiness)

[Workspace decisions](workspace-contract.md) · [Programmable workspaces](workspace-interoperability.md) · [Barrier comparison](portable-workspaces.md#provider-contract)

[Portable workspace and task execution contract](portable-workspaces.md) · [Measured portability results](../acceptance.md#portable-workspace-qualification)

## Available today

The [Go release](../getting-started.md) runs projects in private microVMs. The [Rust preview](../reference/rust.md) has separate instructions and supports additional providers. See the [acceptance report](../acceptance.md) for evidence and limitations.

## Planned workflows

[Workspace groups and verified moves](workspace-groups.md) covers a Gentrix tab or Space, shared dependencies, independent recovery, resumable transfers, custody and target health. [Verified-empty grace](console.md#verified-empty-grace-for-integrations) separates UI close from shutdown.

Start with the [approved delivery order](../../PLAN.md#delivery-order-for-the-practical-track) and [workspace execution and Trials](execution-and-trials.md) for the everyday workflow, independent runtime choices, immutable tools, client API and integration gates. [Practical Bay: migration to Rust](practical-architecture.md) describes the port and component choices.

The interactive previews show the intended experience. See the [implementation plan](../../PLAN.md) for approved priorities.

- [Workspace contract](workspace-contract.md) — identity, configuration, first open and changing barriers.
- [Programmable workspaces](programmable-workspaces.md) — BWF, Gents, Afterburner, delegated APIs and document-backed Drafts. [Ten integration experiments](programmable-workspace-lab.md) cover source, deployment, Trials, transfer, search and cost.
- [Eight approved interoperability decisions](workspace-interoperability.md) — first-class document and Git workflows, transfer profiles, build and release boundaries, recovery and implementation gates.
- [Twelve Source Network workspace experiments](workspace-stack-lab.md) — Git fidelity, managed builds, ACP, search, PINC convergence and a complete application handoff.
- [Ecosystem reuse lab](ecosystem-reuse.md) — twelve follow-up comparisons covering embedded execution, Gents interfaces, database access, scoped search, withdrawal and independent reconstruction.
- [Console](console.md) — find a Bay, resume work and share a terminal.
- [Checkpoints](checkpoints.md) — Live and Draft modes, recovery and reviewed transfers.
- [Protected inputs](protected-inputs.md) and [peer channels](peer-channels.md) — control what agents can read, use and share.
- [Local metadata and Regolith](regolith.md) — dashboard and concurrent writer comparisons, recovery tests and conditions for reconsidering storage.
- [Linux process pilot](process-pilot.md) — experimental results, not a supported alternative to microVMs.

## Historical decisions and proposals

See the [decision register](workspace-contract.md#decision-register) and [engineering decisions](../../PLAN.md#engineering-decisions-and-verification-gates) for the adopted choices. For the alternatives considered, see [folder controls](bay-controls.md), [build and recovery](bay-build-plan.md), [profiles](opus-profile-design.md) and [elastic workspaces](elastic-workspaces.md).
