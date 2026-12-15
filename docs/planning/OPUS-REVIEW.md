# Bay lifecycle review: release blockers

> **Historical microVM review.** See [review outcomes](DECISIONS.md) and the [current implementation plan](../../PLAN.md#modular-delivery-contract) for scope and [operator guide](../getting-started.md) for supported commands.

This is a static read of the snippet only. Nothing was executed.

## Fixes (priority order)

1. **Enroll failure can strand a running VM in a phase that `stop` rejects.**
   - In the `enroll` error path, `a.D.Stop` can fail and leave the VM running.
   - The code still writes `phase "failed"`.
   - `stop()` refuses the `failed` phase, so there is no normal way to stop that VM.
   - Fix: write `failed` only after the runtime is confirmed `stopped` or `missing`. Otherwise keep `creating` (or add a distinct phase) and return the `stopVM` error.
   - Also ignore `se` from `a.D.State` only if you treat an unknown state as "still running".

2. **`finishSwap` commits without rechecking project phase or the stored network value.**
   - On the `bay repair` path, `Ready && p.VM == intent.Old` switches the writer after checking only VM states.
   - It does not check `p.Phase == "stopped"`.
   - It does not validate `intent.Network ∈ {off, balanced, open}`.
   - A corrupted or partial intent file could therefore write an invalid policy into the record.
   - Fix: validate both before `a.S.Save(p)`.

3. **`boot` failure after `D.Start` leaves the phase as `starting` and does not confirm the runtime state.**
   - If `D.Start` errors, the code stops the broker but does not query or stop the VM. The phase stays `starting`.
   - The next `boot` then reattaches to whatever is running, without the broker having been started for that attempt's failure analysis.
   - Fix: after a `Start` error, call `D.State`. Stop the VM if it is running, then set `stopped`, mirroring the later error path.
   - Also make the second `policy.Start` on the `running && starting` resume path safe to repeat, or check first.

4. **`stop` leaves the broker down while the VM may still be running, and the phase is stuck at `stopping`.**
   - After `policy.Stop`, any failure in `inspect`, `quiesce`, `Save`, or `D.Stop` returns with the VM running and no broker.
   - That is acceptable only if a retried `bay stop` is guaranteed to converge. Today it does, through `state == "running"`.
   - Fix: write down this invariant and wrap the errors so they say "re-run bay stop", so operators don't reach for `doctor` or manual removal.

5. **Import prints "network off" but the record may not match.**
   - `finishProject` restores with `--no-net`, but `p.project.Network` comes from `src.project(...)`.
   - If that copies the source policy (for example `balanced`), the next `boot` will grant it. That contradicts the message and the "imported stopped, network off" contract.
   - Fix: force `Network = "off"`, and clear the `Applied`/`Wanted` mismatch explicitly, before `s.Save` in `finishProject`.

## Regression assertions

- **Enroll:** `D.Stop` fails during cleanup → the project is not `failed` while `D.State == running`, and the error includes the stop failure.
- **Swap, Ready=false:** crash after `save()` and before `Restore` → `checkOwner` blocks `boot`. Repair removes only `intent.New`. `p.VM` and `p.Network` are unchanged. The intent file is deleted.
- **Swap, Ready=true:**
  - Crash between `a.S.Save(p)` and `removeOwned(Old)` → repair skips the switch (`p.VM == New`), removes Old, and `Generation` is incremented exactly once.
  - Intent with an invalid `Network`, or project not `stopped` → repair refuses and the record is unchanged.
- **Boot:**
  - `D.Start` error → afterwards the broker is stopped, the VM is not running, and the phase is `stopped`.
  - Profile-apply failure → VM stopped, phase `stopped`, `Applied` unchanged.
- **Stop:** `quiesce` fails → phase is `stopping` and `boot` refuses. A second `stop` reaches `stopped` and persists `Conversation`.
- **Import:**
  - Receipt saved but crash before `s.Save` → rerun reuses the same `claim.VM`.
  - `Ready && !exists` → refuses with "handoff already consumed".
  - The imported record has `Network == "off"`.
  - Rerun after success → "archive already imported".
