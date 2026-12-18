# Local revision journal · experimental

A trusted Linux operator can compare two competing file proposals without letting either submitter update the current release. Keep the executable, store and every ancestor controlling it **outside** the workload. This is a standalone experiment, not a Bay permission service or a stable format.

```sh
export CARGO_TARGET_DIR="$PWD/.build/revision"
cargo build --locked --offline --manifest-path tools/programmable/revision/Cargo.toml
python3 -IB tools/programmable/revision/qualify.py "$CARGO_TARGET_DIR/debug/bay-revision"
```

The [disposable exercise](qualify.py) shows the exact input and command order. Supply `--store` with an absolute private path under a trusted private parent. `init` binds one workspace UUID. `submit` checks an independently obtained SHA-256 over the exact compact Source bytes, including the proposal UUID, base, ordered raw paths and explicit deletions. `inspect` requires the accepted proposal binding. Source here means regular files only (0644/0755), not Git history, symlinks, executable authority or an installation request.

**Competing edits.** Keep both proposals. For a manually reconciled result submit a third complete Source with a fresh proposal UUID, `base` set to the released sibling and `resolves` appended after `deleted` with the other sibling's candidate digest. Both parents must be distinct, have the same base and match the result kind. Deletions are relative to the released side. Inspect both inputs and the result: ancestry records a review relationship, not proof that the result preserves every edit. The release preview identifies both sides. The result needs its own verification and conditional release. Manual `submit` requires parents first; local replay can supply them. Neither imports evidence, permissions or approval.

`attest` records an **operator assertion**, not proof that tests ran or that the verifier is authentic. Author and issuer strings are labels. `release` previews a decision tied to the evidence, operation ID and expiry. Confirm only that reviewed decision; a competing release invalidates the old base. Retry the same operation to retrieve its receipt. `export` creates a new private Git index and objects, not a commit or a write into an existing checkout. No network, automatic publication, external authorization or disaster-recovery guarantee.

## Offline outbox and explicit local replay

Use two independent private journals **on the same host**, initialized with the same workspace UUID. A trusted operator controls both. No daemon, discovery, network, identity service or cross-device custody transfer is involved. `transport` without arguments shows the local `endpoint` pin and gate. Record the recipient's pin independently before disconnecting. It binds the journal, workspace, absolute path and directory identity; replacing or relocating the recipient requires a new pin and operation.

```sh
rev="$CARGO_TARGET_DIR/debug/bay-revision"
"$rev" --store "$recipient" transport                 # record endpoint as $pin
"$rev" --store "$sender" transport offline
"$rev" --store "$sender" queue "$candidate" "$pin" "$operation"
"$rev" --store "$sender" outbox

# Only after both sides agree to exchange Source:
"$rev" --store "$recipient" transport receive
"$rev" --store "$sender" transport send
"$rev" --store "$sender" replay "$operation" "$recipient"
# Inspect review.scope and missing, then use the reviewed plan_id:
"$rev" --store "$sender" replay "$operation" "$recipient" --confirm "$plan_id"
```

Use a fresh non-nil UUID for `operation`. `queue` records one immutable selection without touching the recipient. The same operation cannot be redirected or rebound. Queue each independent tip you want to send. For exchange in both directions use `transport both` on each side and separately review each direction. `offline` is the default and persists across restarts. A direction change at either end invalidates old plans, even after reconnect. Enabling a direction never sends anything. These switches govern `replay`, not the operator's direct file access or manual `submit`.

Confirmation covers **all** listed Source revisions, not just the current gaps. Replay checks both `base` and `resolves` recursively and sends only missing accepted proposals, parents first. It checks candidate digests and proposal bindings, not counts. A missing sender parent, conflicting UUID or corrupt accepted object stops replay. Declared `dependencies` are inert references, not ancestry or permission to fetch other objects. The scope limit is 4,096 distinct revisions and 64 MiB of compact Source in total, with the existing 8 MiB per-object limit.

Use `--batch N` on confirmation to send at most N missing revisions. A partial transfer can leave accepted proposals at the recipient. `outbox` distinguishes `pending`, `attempted-unconfirmed` and `delivered`. After interruption or a lost reply, inspect the preview and repeat the same confirmation while the endpoints and gates are unchanged. Replay reconciles the recipient's bindings and durable delivery receipt before acknowledging completion. The receipt records delivery of the selected ancestry only, not whole-journal equality, verification, conflict resolution or release. Both sides keep competing proposals and decide releases independently. This lab retains plaintext proposals and delivery records; it does not protect against a hostile operator or store rollback.
