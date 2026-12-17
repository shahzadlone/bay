# Local revision journal · experimental

A trusted Linux operator can compare two competing file proposals without letting either submitter update the current release. Keep the executable, store and every ancestor controlling it **outside** the workload. This is a standalone experiment, not a Bay permission service or a stable format.

```sh
export CARGO_TARGET_DIR="$PWD/.build/revision"
cargo build --locked --offline --manifest-path tools/programmable/revision/Cargo.toml
python3 -IB tools/programmable/revision/qualify.py "$CARGO_TARGET_DIR/debug/bay-revision"
```

The [disposable exercise](qualify.py) shows the exact input and command order. Supply `--store` with an absolute private path under a trusted private parent. `init` binds one workspace UUID. `submit` checks an independently obtained SHA-256 over the exact compact Source bytes, including the proposal UUID, base, ordered raw paths and explicit deletions. `inspect` requires the accepted proposal binding. Source here means regular files only (0644/0755), not Git history, symlinks, executable authority or an installation request.

**Competing edits.** Keep both proposals. For a manually reconciled result submit a third complete Source with a fresh proposal UUID, `base` set to the released sibling and `resolves` appended after `deleted` with the other sibling's candidate digest. Both parents must be distinct, have the same base and match the result kind. Deletions are relative to the released side. Inspect both inputs and the result: ancestry records a review relationship, not proof that the result preserves every edit. The release preview identifies both sides. The result needs its own verification and conditional release. A disconnected recipient must submit dependencies first and make its own release decisions; importing Source does not import evidence, permissions or approval.

`attest` records an **operator assertion**, not proof that tests ran or that the verifier is authentic. Author and issuer strings are labels. `release` previews a decision tied to the evidence, operation ID and expiry. Confirm only that reviewed decision; a competing release invalidates the old base. Retry the same operation to retrieve its receipt. `export` creates a new private Git index and objects, not a commit or a write into an existing checkout. No network, automatic publication, external authorization or disaster-recovery guarantee.
