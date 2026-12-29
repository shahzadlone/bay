# A Gents plugin that checkpoints its work in Bay

**Linux research prototype.** Build the [example JS application](app/src/main.js) on a private Gents node, package its source with a Rust [BWF profile](bwf/PROFILE.md), rebuild on a second node and run four managed steps in one conversation. The application reads a number, doubles it, requests a new result file and asks for a verified checkpoint. It never gets the Bay management pipe or a mount of the data workspace.

[Design](../../docs/design/programmable-workspaces.md) · [Initial experiments](../../docs/design/programmable-workspace-lab.md) · [Qualification driver](qualify.py)

## Run the example

Use a trusted checkout on Linux x86-64 as a **non-root** user. Prepare the [Rust host and Process dependencies](../../docs/reference/rust.md), including the supported Bubblewrap and an available delegated cgroup. Use Python 3.11+ with the standard library, the repository Rust toolchain and an approved [Gents v1.0.0-rc8 GNU/Linux executable](https://github.com/gents-ai/gents/releases/tag/v1.0.0-rc8). The runner checks the extracted executable SHA-256 `edc72d85f5a1bb1923fc0eca09077a1d9fd92b491e5e42ecb445546c0d882f72`. No standalone Burn, paid inference, existing Gents home or network service is needed. Build dependencies and the Gents download are separate from offline execution.

From the repository root, set `GENTS` to the absolute path to that executable. In Bash:

```bash
cargo build --release --locked -p bay-cli --bin bay
export CARGO_TARGET_DIR="$PWD/target/bwf"
cargo build --locked --manifest-path tools/programmable/bwf/Cargo.toml
args=(--bay "$PWD/target/release/bay" --gents "${GENTS:?set GENTS}" \
      --bwf "$CARGO_TARGET_DIR/debug/bay-bwf")
python3 -I -B tools/programmable/demo.py "${args[@]}" --number 21 --rounds 2
```

Expect JSON with the BWF SHA-256, source and artifact digests, `resident_calls: 8`, two outputs of `{"n":42}`, a distinct checkpoint per output and elapsed milliseconds. Each round uses a new data Draft. The runner creates a temporary `HOME` and `BAY_HOME` under `/tmp` and removes them on normal exit, including checkpoints and synthetic identities. IDs in the report describe that run; they are not usable afterward. The private application profile accepts a fixed source layout, not arbitrary projects. The demo takes an integer in `[-2^51, 2^51]` and 1–10 rounds.

To keep the **source only**, choose a new output in a trusted directory. This file is plaintext, includes synthetic build references and contains neither a node home nor a data checkpoint. Use the digest returned by the originating operation, not a digest recomputed from an untrusted download. With `jq`:

```bash
lab=$(mktemp -d)
python3 -I -B tools/programmable/demo.py "${args[@]}" --out "$lab/app.bwf" > "$lab/report.json"
pin=$(jq -er .sha256 "$lab/report.json")
"$CARGO_TARGET_DIR/debug/bay-bwf" inspect "$lab/app.bwf" "$pin"
"$CARGO_TARGET_DIR/debug/bay-bwf" unpack "$lab/app.bwf" "$pin" "$lab/source"
diff -r tools/programmable/app "$lab/source"
```

## What runs where

```mermaid
sequenceDiagram
    participant Author as Author Gents Draft
    participant Host as Trusted host
    participant Node as Recipient Gents Draft
    participant Data as Data Draft
    Host->>Author: Build and verify bundled source and test
    Author-->>Host: Files, header and build receipt
    Host->>Host: Compare bytes, pack, pin and unpack BWF
    Host->>Node: Rebuild on a different identity
    Node-->>Host: Local verified artifact and receipt
    loop One conversation, one pending call at a time
        Host->>Node: Run managed JS with one step input
        Node-->>Host: Requested effect or final acknowledgement
        Host->>Host: Validate local artifact, grant and expected effect
        Host->>Data: Scoped download, create or checkpoint as applicable
    end
    Host->>Data: Reopen with a fresh client and verify result
```

- [Host](host.py): starts an isolated, offline Process Draft for each Gents node. The private adapter is the existing [v1 client](../../scripts/rust-adapter.py). One temporary Unix listener in the node's private home is unlinked immediately after connecting. The guest receives only the fixture channel. Bay bounds the node run to 180 seconds and can cancel the scope from a second connection. The controller verifies the final execution receipt.
- [Guest driver](node.py): starts the actual Gents server on isolated loopback with P2P and bash off. A deterministic local chat-completions driver issues `config` tool calls, matching the active prompt and each outstanding tool ID. It supplies no model decisions. The recipient stays resident across rounds. One `gents -p` conversation per round lets the host inspect a result before sending the next input. The JS uses Gents' [embedded Afterburner QuickJS/WASM path](https://github.com/gents-ai/gents/blob/56699e38c91eed831fa471f03804641462c07bdf/crates/gents-pack/src/plugin/script_engine.rs). This is not a claim that JS globals, linear memory or a particular VM instance survive individual calls.
- [Workflow](workflow.py): matches Gents' file inventory, exact text, source digest, build status, artifact, archive and receipt. It requires a second issuer and fresh receipt after transfer. Each `source run` must reference the selected local artifact and report a dry run without installation or database writes. No imported receipt grants permission. The bundled application yields a request, **not a direct host syscall**.
- **Effects:** a one-use, short-lived step grant is bound by the host to the specific offline target. Only reading `input.json`, creating the exact expected `result.json` and requesting one manual checkpoint are accepted, in order. The fourth call acknowledges the returned point. The host checks the checkpoint head, uses Bay's owner/generation/policy binding, validates readback and runs checkpoint verification. A failed request consumes the grant. No arbitrary argv, target, path, label, network access, install, wiring or Apply. The flags on the JS engine are not the only boundary.

**Which build can ask for a host effect?** Each of the four `source run`
calls is followed by `source get` before accepting its output. The host
checks the recipient issuer, current source, archive, artifact, build
receipt and absence of an installation. Four runs plus four checks use
the full eight-call turn. `build_checks` counts these extra observations.
A changed receipt invalidates an old grant even after restoring the same
source. Earlier effects are not rolled back. These are separate local
observations, not a simultaneous snapshot across Gents and Bay.

**Does reverting source revert a deployment?** No. The offline qualification
runs the installed fixture on 11 after each step. It returns 22, still
22 after building a replacement, 33 after deploying it, still 33 after
rebuilding the original and finally 22 after a fresh local installation.
The driver checks the selected installation receipt across restarts and
refuses a stale install preview. Installed output is inspected as data;
no workspace operation is granted by this check. The ordinary demo
requires an uninstalled build and does not deploy.

### After losing a controller

Before asking Bay to create the output, the driver syncs a private
`workflow-RUN_UUID.json` and its directory. It records the target, previous
save, manifest pin and expected file descriptors. Keep this local: even
hashes can reveal small inputs. There is no step token, login or permission
to resume. The fixture removes this evidence with its temporary registry.

`workflow.reconcile(host, run, ident, value)` uses a fresh pipe to look up
the two operation receipts. It independently derives their request digests,
verifies the saved point and its parent, and checks the live project against
the exact expected result. It never submits either mutation. An incomplete
pair, changed target, different most recent save or working edit means the
result is **not confirmed**; review the files rather than restarting the job.
This verifies Bay effects, not whether the plugin received the final reply.

### Recovering source without the author registry

The qualification driver saves the reviewed BWF in a manual checkpoint
of a third, initially empty Draft. It removes the staged file and disposes
of the author and recipient registry, including both loose projections.
It then extracts the checkpoint into a separate private directory, rejects
a wrong pin, compares the recovered bytes with the independent Python
reader, rebuilds under a fresh Gents identity and runs the workflow again.
`recovered_source: checkpoint` describes the **source only**. The new
node gets no prior installation, session, service grant or usable approval.
The old working Draft remains empty. A requested `--out` copy is never
used for recovery.

## Qualification

```bash
cargo test --locked --manifest-path tools/programmable/bwf/Cargo.toml
python3 -I -B tools/programmable/qualify.py "${args[@]}" --number -3 --rounds 5
```

The [nine Rust profile tests](bwf/tests/profile.rs) cover a canonical interoperability vector, Unicode and line endings, incorrect pins, tampering with recomputed pins, schema and authority injection, size boundaries, invalid input, linked files, special entries and no-replace publication. The resident drill additionally covers:

- Duplicate, oversized and incomplete messages; disallowed execution and paths, target substitution, extra fields, wrong sequence, expired, revoked and replayed grants, incorrect output including boolean vs numeric zero, source overwrite and stale head. These denial cases call the real host gate, separate from the managed positive path.
- Drop the client before receiving a checkpoint reply. Query the receipt from a new client, replay the same operation without a second checkpoint, refuse changed input under the same ID and reject overwriting the published result.
- Reject a mismatched artifact. Cancel the active node through Bay, check the cancellation receipt and restart it on the same home. Require the original identity and verified build receipt. Change the source, check stale execution refusal, fail the test and verify installation preview is unavailable.
- **Qualification only:** rebuild the original source, reject the old installation preview, then review a fresh [Gents install](https://github.com/gents-ai/gents/blob/56699e38c91eed831fa471f03804641462c07bdf/crates/gents-tools/src/builtin/self_config/command/source/install.rs#L871-L914) for the fixed `node/bayapp` fixture in its disposable offline node. Require no pins to move. A separate host operation installs it without wiring it to any agent. The unchanged build now has an installation receipt: refuse the earlier uninstalled workflow before a host effect, restart the node and verify that receipt again. This does not grant installation to the plugin, install anything on the host, or exercise production deployment.
- Hold a real `gents -p` turn open after a write request and, separately, after a checkpoint request. Revoke the pending step and cancel the node from a second pipe without closing the conversation first. Compare the final cancellation receipt, cold-open the same identity and confirm only previously accepted effects remain. This tests cancellation between plugin and host, not interruption inside a filesystem commit.
- Transfer between two fresh local identities. Recheck a fresh build, then verify independent results and checkpoints with a new client. The control runs use `-3` regardless of `--number`; use `--number -3` for matched arithmetic.

### Recorded Linux run

The timing starts with the first managed request and ends after checkpoint acknowledgement. It includes the delegated Bay effects, not initial enrollment, building, BWF packing or final independent readback. Local tmpfs, Gents rc8, Python 3.14, no external model. The two controls use the recovery node; the five single-turn rounds use the fresh recipient. Controls are single observations, not stable latency estimates.

| Four managed calls per result | Samples | Elapsed ms |
| --- | ---: | ---: |
| Reopen the initialized node for every call | 1 | 14,816.45 |
| Keep the node, start four client conversations | 1 | 7,634.38 |
| Keep the node and use one conversation | 5 | 1,166.45 median (1,160.00–1,321.23) |

All five recipient rounds returned `-6`, each with a distinct verified point. The exported source and test compared byte-for-byte after an independent unpack. Zero and the positive integer limit also succeeded. The first out-of-range integer and an unapproved executable were refused. The [earlier standalone Burn timings](../../docs/design/programmable-workspace-lab.md#10-overhead-and-comparison-limits) used a different transport and must not be treated as the control for this experiment.

## What remains experimental

This is an opt-in, single-writer fixture with an application-specific output verifier, not a general JS/TS SDK or a new mode of the production `bay` command. The host requires `project_guard_v1`. Each read, create and save checks both the original checkpoint manifest and the expected files under the same stopped workspace lock as its effect. An edited input, unexpected directory or competing checkpoint invalidates the next step. A later refusal does not roll back a created file. The lock coordinates Bay writers, not independent same-user edits during the action.

Step tokens are ephemeral and travel through synthetic tool requests; do not send secrets. Reconciliation covers only the fixed local workflow, not resuming partial work. A production binding still needs stronger caller authentication, cancellation during long-running effects, independent verifier suites, license review and cross-device qualification. No user workspace, privileged host service or persistent login is needed for this drill.
