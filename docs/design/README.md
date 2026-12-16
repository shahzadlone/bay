# Bay design

[Interactive product walkthrough](https://raw.githack.com/shahzadlone/notes/main/artifacts/bay-private-workspaces-for-coding-agents.html) · [Full product field guide](https://raw.githack.com/shahzadlone/bay/refs/heads/main/docs/artifacts/product.html) · [Compare barriers](https://raw.githack.com/shahzadlone/bay/refs/heads/main/docs/artifacts/barriers.html)

[Illustrated guides and interactive experiments](../artifacts/) · [Portable workspace and task execution contract](portable-workspaces.md)

## Available today

The [Go release](../getting-started.md) runs projects in private microVMs. The [Rust preview](../reference/rust.md) has separate instructions and supports additional providers. See the [acceptance report](../acceptance.md) for evidence and limitations.

## Planned workflows

Start with [Practical Bay: migration to Rust](practical-architecture.md) for the port sequence, component choices and release gates.

The interactive previews show the intended experience. See the [implementation plan](../../PLAN.md) for approved priorities.

- [Workspace contract](workspace-contract.md) — identity, configuration, first open and changing barriers.
- [Console](console.md) — find a Bay, resume work and share a terminal.
- [Checkpoints](checkpoints.md) — Live and Draft modes, recovery and reviewed transfers.
- [Protected inputs](protected-inputs.md) and [peer channels](peer-channels.md) — control what agents can read, use and share.
- [Linux process pilot](process-pilot.md) — experimental results, not a supported alternative to microVMs.

## Historical decisions and proposals

[Saved defaults](https://raw.githack.com/shahzadlone/bay/refs/heads/main/docs/artifacts/review.html) and the [engineering review](https://raw.githack.com/shahzadlone/bay/refs/heads/main/docs/artifacts/engineering-review.html) record earlier choices. For the alternatives considered, see [folder controls](bay-controls.md), [build and recovery](bay-build-plan.md), [profiles](opus-profile-design.md) and [elastic workspaces](elastic-workspaces.md).
