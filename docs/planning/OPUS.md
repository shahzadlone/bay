# Bay on microsandbox v0.8.4 + Session Map (Go): Delivery Plan

> **Historical microVM record.** See the [current implementation plan](../../PLAN.md#modular-delivery-contract) for scope and [operator guide](../getting-started.md) for supported commands.

## Delivery sequence

**M0. Spike and pin (1 week)**
- Pin microsandbox v0.8.4 by checksum.
- Record what it actually gives you: VM isolation boundary, volume semantics, snapshot/stop behavior, networking controls.
- Write down every gap. Assume nothing beyond what you measure.
- **Gate:** one guest boots, writes to a volume, stops, restarts, and the data survives. You can show the guest has no host filesystem or socket access except declared mounts.

**M1. Session Map (standalone Go binary)**
- SQLite state with one row per bay: id, state (`saved`/`active`/`fenced`), volume path, config version, generation counter.
- Hard limits of 50 saved and 25 active, enforced in a transaction rather than in the UI.
- **Gate:** a concurrency test with 100 parallel create/activate calls never exceeds the limits. Kill -9 mid-transition recovers to a consistent state.

**M2. Durable guest-private repos**
- One volume per bay. Repos live only in the guest volume, never bind-mounted from host `$HOME`.
- **Gate:** bay A cannot read bay B's volume, verified by a path-traversal test and by checking mount tables.

**M3. omp + guest tmux**
- tmux runs inside the guest. The host attaches through the microsandbox exec channel, not SSH with shared keys.
- **Gate:** detach, then reattach after host CLI restart, keeps the session. Stopping the bay cleanly ends tmux.

**M4. Selected versioned personal config**
- Use an explicit allowlist manifest (dotfiles, omp config) with content hashes, copied in at a pinned version.
- Never sync `~/.ssh`, credential helpers, or shell history.
- **Gate:** the manifest diff is shown before apply. A secret-pattern scan blocks known token formats.

**M5. Offline backups + explicit fencing**
- Back up only stopped or fenced bays.
- Fencing works in this order: mark `fenced` in the Map, bump the generation, stop the VM, then snapshot the volume.
- Restore requires the generation to match. A stale writer gets rejected.
- **Gate:** a restore drill from a cold backup passes. A fenced bay cannot be activated or written until explicitly unfenced. Two-writer tests show a stale generation is refused.

**M6. Scoped Git/model broker**
- The host-side broker holds the real credentials. Each guest gets a short-lived, bay-scoped token over a vsock or unix channel.
- Git scope is per-repo allowlist with push restricted to named remotes and branches. Model scope covers endpoint, quota, and audit log.
- Guest egress is default-deny except to the broker.
- **Gate:** a token from bay A is rejected for bay B's repo. Revoking a token takes effect within N seconds. No long-lived credential exists anywhere in the guest image or volume (verified by a grep plus memory scan of a test guest).

**M7. Clean workers**
- Ephemeral bays from an immutable image with no personal config and a fresh volume, destroyed on exit.
- **Gate:** after exit there is no residual volume, token, or process. Repeated runs are byte-identical at start.

## Cross-cutting security gates (block release)
- Threat model is signed off and lists the trust boundary as the microsandbox VM.
- Fuzz the broker protocol, then complete an external review of the broker.
- Audit log is append-only and covers activate, fence, restore, and every token issuance.
- Each microsandbox version bump re-runs the M0, M2 and M6 isolation suites.

## Failure cases to design for
- Host crash mid-activation leaves an orphan VM. Reconcile the Map against the actual VMs on startup.
- Disk fills during backup. The backup must be atomic (temp file then rename) and must not leave a partial snapshot marked as valid.
- Broker down means guests fail closed: no fallback to embedded creds.
- A guest exploit reaching the host is out of scope for mitigation, but it is detected through broker anomaly logs.
- Config drift: a guest edits a synced file. It is either a one-way copy or the conflict is surfaced, never silently merged.
- Hitting the 25-active limit gives a clear refusal, not auto-eviction.

## What not to promise
- **Isolation:** no isolation stronger than microsandbox v0.8.4 actually provides, since it is a young project. Don't call it multi-tenant hostile-safe.
- **Backups:** no live or hot backups and no point-in-time consistency for running bays.
- **Exfiltration:** no zero data exfiltration. A guest with a model or Git token can still leak data it has access to.
- **Limits:** no guarantee that 25 active bays fit on a given machine; that depends on RAM/CPU budgets.
- **Upgrades:** no seamless upgrades across microsandbox versions without migration testing.
- **Secrets:** no secret scanning that catches everything.
