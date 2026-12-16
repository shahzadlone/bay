# Bay on Linux · Rust preview

Start with a **disposable, synthetic project**. This is a separate binary from the [Go release](../getting-started.md). Don't point it at your personal registry. Keep a separate backup. A Draft protects the original, not the copy you allow an agent to edit. The host operator and other unrestricted processes under that account are trusted.

## First open

Use unprivileged x86-64 Linux, the pinned Rust toolchain, `/usr/bin/bwrap` 0.13.1, user namespaces, seccomp and a delegated cgroup v2 user session. Use a local filesystem and a short private path for Unix sockets. A refusal is not a request to launch the agent outside Bay.

```sh
cargo build --locked -p bay-cli
export PATH="$PWD/target/debug:$PATH"
lab=$(mktemp -d)
export BAY_HOME="$lab/state"
bay init
mkdir "$lab/example"
cd "$lab/example"
printf 'original\n' > hello
bay enroll demo --from . --quiesced --allow-exchange --yes
bay plan
bay
```

`--quiesced` means **you stopped other writers**. Enrollment copies the source, including ignored files and Git metadata. Remove sensitive inputs first. `--allow-exchange` opts into reviewed host changes; omit it for a private experiment. `--empty` starts without a copy. Keep the registry outside the source. The name can change; the UUID identifies the workspace. Use `--id demo` outside the binding or when ambiguous.

In the new terminal, write `echo edited > hello`. Press **Ctrl-]**. The shell stays alive. From the host, use `bay` again to reattach, or `bay -i` to browse. Git observations don't fetch and can't establish that a remote tracking ref is fresh.

| Second terminal | Result |
| --- | --- |
| Watch | Output only. Ctrl-] leaves the viewer. |
| Request control | The writer presses Ctrl-] and reviews on the host. The request expires after 30 seconds. |
| Open separate shell | A different prompt with the same writable files and routes. Use `bay terminals` then `bay attach SHELL_UUID` to return. |
| Cancel | No change. |

## Save and bring back work

From the host:

```sh
bay checkpoint --label 'before review'
bay stop
bay checkpoint list
bay checkpoint usage
bay apply --path hello --dry-run --json
```

Review the direction, paths and content. `bay apply --confirm PLAN_ID` commits the reviewed Draft → original change. **Absorb** goes the other way. Resolve divergent edits before overwriting either side. `bay restore POINT -n` previews recovery, `bay restore POINT --confirm PLAN_ID` executes it. Keep the receipt for `bay restore --undo RECEIPT -n`. Re-review if inputs change. A running shell is not a checkpoint; after a crash, saved files can survive but process memory and unflushed edits cannot. `bay emergency-stop` skips the stop checkpoint.

The host-owned `$BAY_HOME/workspaces/UUID/bay.toml` is the candidate, not the approved lock. Edit existing sections rather than duplicating tables. Review with `bay config refresh -n`, then use `bay config refresh --confirm REVIEW_ID`. Changing the candidate invalidates an earlier review.

```toml
[checkpoints]
frequency = "minimal"
retain = 3
interval_minutes = 0

[lifecycle]
on_detach = "keep"
on_empty = "stop"
idle_shutdown_minutes = 0
```

Minimal saves before normal stop. Manual disables that automatic trigger. Balanced adds pre-write captures; frequent also captures opening, reattachment and handoff. Optional overrides include `on_open`, `on_stop` and `on_handoff`. Use `retain = "all"` for unlimited history. Protected and pinned points are separate. Idle shutdown concerns empty runtimes, not a quiet detached build. Process Drafts share host memory and filesystem capacity; checkpoint retention is not a RAM limit.

For an encrypted archive, keep the key **away from** the archive and project. Test recovery outside the registry:

```sh
bay keygen "$lab/key"
bay export --key "$lab/key" --out "$lab/demo.bay"
bay verify --key "$lab/key" "$lab/demo.bay"
bay import --key "$lab/key" --out "$lab/recovered" "$lab/demo.bay"
```

Import produces inert files, not a running clone or fresh authorization. Review those files before using them. Do not expect credentials or active grants to transfer.

For a Go v1 **VM backup**, use `bay import --vm --key KEY --out NEW_DIR ARCHIVE`. The private directory contains `manifest.json` and `object-000`, `object-001`, … in manifest order (I: image, S: snapshot, P: profile). Treat these as sensitive plaintext. Bay checks the authenticated end and every object before publishing the directory. It refuses owner-bound moves. Extraction neither boots nor registers the VM.

## OMP and network access

The default shell lets you start tools yourself. To stage an approved OMP executable and have Bay select a conversation, enroll a **new** project:

```sh
mkdir "$lab/agent" && cd "$lab/agent"
bay enroll assistant --from . --quiesced --yes --omp-binary "$(command -v omp)" --entry omp -- omp --auto-approve
bay policy grant-model local --url http://127.0.0.1:8080/v1/chat/completions --model demo --ttl 15m
bay policy list
```

Configure the private OMP provider with the sandbox base URL `http://127.0.0.1:48891/local/v1` and model `demo` before opening. The example assumes a trusted compatible host service on port 8080. Your host subscriptions, login databases and home are **not inherited**. `bay entry status` inspects the selection. Bay supplies the session ID or exact resume path; don't add `--continue` to that preset. `bay entry select UUID` chooses existing history; `bay entry reset` forgets the selection, not the transcript. The Pi preset isn't qualified here.

Balanced is a broker, not open Internet. Every process in a run can use that run's routes. Grant Git fetch and push separately; push can affect any ref the upstream accepts. For an authenticated route, `--header Authorization --credential-ref ABS_PATH` references a private operator-owned tmpfs file containing the complete header value. Never put credentials in argv, the project or an export. The approved service must not echo credentials. New grants require a new run. `bay policy revoke local` interrupts outstanding access; it can't undo an operation already sent. Use `--network off` at enrollment for no broker.

## Change the runtime

Process uses host system tools. Container uses a verified private `/usr` with the same host kernel. This is **not** a general Docker image importer. Supply a Linux amd64 OCI layout with one uncompressed regular-file/directory layer under `usr`, including Bash, `true` and their runtime libraries. No whiteouts, device files or links. Use the manifest digest from a trusted source.

```sh
bay image add --oci "$layout" --digest "$digest"
bay migrate --id demo --barrier container --oci "$digest" --key "$lab/key" --out "$lab/before-container.bay" -n
```

Use a stopped, ungranted shell Draft without peer channels. Repeat with `--confirm PLAN_ID` instead of `-n` after review. The destination runs offline. The UUID, files and history stay together; live memory does not migrate. Return with `--barrier process`, omitting `--oci` and choosing a new backup path. A changed image or stale review is not approval.

The archive captures the reviewed history **before** a migration checkpoint can expire older points. If the backup fails, retention is unchanged. After interruption the approved lock determines which runtime resumes. Bay preserves conflicting manual edits and refuses to guess which preferences should win.

**Offline microVM** is a separate enrollment, not that conversion. With KVM, a pinned MSB runtime, Python 3.11+, curl and the musl Rust target, from the checkout:

```sh
rustup target add x86_64-unknown-linux-musl
scripts/rust-guest-image.py --fetch
scripts/rust-guest-image.py
image=$(bay image add .build/rust-guest-image/shell.tar)
bay enroll --image "$image" --network off vm-demo
```

Use a trusted runtime path without writable ancestors. `--repo ABSOLUTE_BUNDLE --commit OID` seeds an offline checkout. Default sizing is 768 MiB, one CPU and 2 GiB disk; supported disk sizes are 2, 4 and 8 GiB. This is not elastic host memory. The shell image overlays verified packages, not a general package-managed installation.

## Exchange a note

Two stopped local Drafts can opt into reciprocal channels in their approved configs. Use the other UUID on each side. Set both directions below to `out` on the sender and `in` on the receiver. `none` denies and `both` permits either direction subject to the other endpoint.

```toml
[peers]
direction = "out"
[[peers.channels]]
peer = "7fe52cde-0919-45e6-9220-3c1c38a7d122"
channel = "build"
direction = "out"
type = "note.v1"
max_bytes = 1024
ttl_seconds = 600
review = "each"
```

```sh
printf 'Build passed' | bay peer --id "$sender" note "$receiver" build
bay peer --id "$sender" release "$receiver" "$exchange" --confirm "$sender_plan"
bay peer --id "$receiver" receive "$sender" "$exchange" -n
bay peer --id "$receiver" receive "$sender" "$exchange" --confirm "$receiver_plan"
```

The first review produces an exchange ID and release plan. The receiver independently reviews the staged note. Receipt does not write a project file or execute text. This is same-host custody, **not** remote PINC replication or Vera authorization. `bay observe` and `bay catalog query --json` use the local observation journal. Do not grant administrative privileges to get a remote projection working.

**Not a release replacement:** Live editing, arbitrary OCI images, transparent VM conversion, cross-machine authorization and complete backup compatibility remain outside this preview. See [the release gates](../../PLAN.md).
