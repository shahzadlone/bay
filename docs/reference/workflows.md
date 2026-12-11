# Checkpoints and disposable workers

Use `checkpoint` to save a Git working tree. Use `worker create` to give a sibling VM a **different**, deliberately smaller input; use `worker result` to take back a patch without changing the parent. Both read a **running** project. Start a stopped parent with `bay exec P -- true` or `bay open --id P`. Pause competing editors, builds and Git operations during capture or apply: an operator lock serializes Bay commands, not processes already running in a guest.

## Checkpoint

```sh
bay checkpoint --id app
```

The guest builds a synthetic commit from its current tracked working tree and nonignored untracked files, parented to the checked-out commit. It does not advance the original branch, commit the real index, or copy the host checkout. Bay streams a standalone bundle to a private, digest-named file under `$BAY_HOME/workflows/checkpoints/app/`. It imports HEAD into an empty temporary bare repository and runs `git fsck --strict` before reporting the local backup. The path and SHA-256 are printed. A failed verification reports the capture as **unverified**, not as a backup. `checkpoint` is Git recovery, not a lossless workspace snapshot: the index/working-tree split, other refs, ignored files, uncommitted submodule contents, `$HOME`, sessions and tools are not independently backed up. Use cold export for those. Treat bundles and patches as sensitive plaintext; store backups outside the agent's authority. A bundle can seed a **new** project with `bay enroll --repo /absolute/path/to/checkpoint.bundle --image IMAGE_SHA new-id`.

### One explicitly approved publication (optional)

```sh
bay checkpoint --id app \
  --push-url https://git.example.org/private/app.git \
  --approve-ref refs/heads/bay-wip/app/friday
```

Providing **both** flags authorizes disclosure of this checkpoint and its ancestor history to this exact HTTPS repository and ref. The final component must be a single Bay ID slug. The ref is not a confidentiality mechanism: use a server/repository with **verified private ACLs** and a token confined to that repository/ref. Anyone with read access to the repository may be able to fetch these objects. Never push a sensitive checkpoint to a public repository.

**Strict-off permits only a local backup.** With `--push-url` on an off project, Bay retains the verified bundle and reports the denied publication without reading a bearer or contacting the remote. If network access is intended, explicitly stop the project, `bay set-network app balanced`, then `bay start app`. An allowed publication grants the guest no new access. Guest remotes and guest config cannot supply the publication URL, ref, credential or host command. No force, mirror, tags, alternate transport, credential helper, hooks, redirects, SSH agent, or mount. Host `/usr/bin/git` operates in the controller's private bare repository, not an operator checkout.

For authentication add `--bearer-stdin` and pipe one short-lived bearer from a trusted **operator-side** credential source; do not put it in shell history or a CLI flag. A private CA can be selected with `--ca-file /absolute/path/to/ca.pem`. The server certificate and host must validate. Without these options the client uses normal system CA roots and no operator credentials. The endpoint and receipt (never the token) are stored locally. Operator secrets remain accessible to other processes running with the same unconfined host identity; use a protected controller account.

A durable `attempted-unconfirmed` receipt precedes the first network command. `publication confirmed` means Git acknowledged the push. Failure, timeout, crash, or disconnect is **not** proof that the remote did not advance. Inspect the remote ref through the operator's trusted read path and compare with `git bundle list-heads /path/to/file.bundle HEAD`. Keep the local bundle. Bay refuses to replay an attempted ref on that project, even after a failure or through another spelling of the repository URL; for a deliberately new publication choose a fresh ref. No background retries. `not published (local only)` is a successful local checkpoint, not a successful push.

## Sibling worker

```sh
bay worker create --parent app --id review-a --ttl 2h --include src/draft.go
bay exec review-a -- git status --short
bay open --id review-a                  # ordinary interactive guest shell
bay worker result --id review-a         # seals patch, prints patch_sha256, deletes worker VM
bay worker review --id review-a --digest FULL_SHA256
bay worker apply  --id review-a --digest FULL_SHA256   # only after reviewing
bay worker discard --id review-a        # permanently drop returned patch
```

* **Disclosure:** a fresh VM from the parent's pinned image, with its own disk and home. The default seed is *every file in the committed HEAD tree*, as a single orphan commit. Parent Git history, ref notes, branches/remotes, checkout config/hooks, private home, profile, conversations and grants are not cloned. This is history scrubbing, **not secret detection**: secrets, private notes or dangerous code already committed in that tree or baked into the base image will be disclosed. Inspect the tree and image before forking. Do not use an image that embeds credentials.
* **WIP:** repeat `--include` for exact, clean, nonignored relative file paths, not directories/globs. This selects current working-tree bytes (or a deletion), not the staged-only value. No other WIP is sent. Symlinks are Git symlink entries, not host reads. No host repo/home/workdir mounts. Worker IDs must be fresh. No worker-of-worker, inherited profile/credentials or network grants; network is off. Worker activity cannot ask Bay to push, apply, read another host file or select a host command.
* **Return:** `result` computes a binary Git patch relative to the original seed, including committed worker changes, tracked modifications/deletions and nonignored untracked files. It seals the bytes under SHA-256, retires the VM and **does not apply or publish**. A repeated `result` after a successful seal reports the same digest and finishes an interrupted teardown. If a worker is stopped but still in its lifetime, start it before obtaining its result. An empty change is a valid patch. Stream caps: 512 MiB per checkpoint/seed; 64 MiB per returned patch. A truncated stream is an error.
* **Review:** `review` verifies the requested digest and prints the entire diff with terminal controls and non-ASCII bytes escaped, literal backslashes doubled. Binary Git patch data isn't a semantic review of a binary; reject it or inspect the sealed `$BAY_HOME/workflows/workers/ID/DIGEST.patch` in a separate isolated environment. Treat everything in a patch as untrusted code. Do not pipe a worker's raw bytes into a shell or terminal.
* **Apply:** requires the exact digest, the same parent instance, checked-out commit and selected seed tree. A changed HEAD or selected WIP is stale. In the parent guest, a temporary index verifies the expected tree and Git rejects conflicting touched files; no forced application, real-index rewrite, automatic commit, host hook or host checkout write. Unrelated local work stays private. A durable apply intent prevents automatic replay on a transport error; inspect the actual parent after an unconfirmed return. Recreate from a fresh seed if necessary. `discard` never reverts an already applied change.
* **Expiry:** default two hours, positive TTL up to seven days. After the recorded deadline controller admission refuses new opens, execs and results. `bay worker gc` removes expired, incomplete and already-returned worker VMs; `bay worker discard --id ID` tears one down immediately, including any saved patch. Schedule `bay worker gc` under the same private controller identity to reclaim resources unattended. There is **no background timer**: an already-running process/attachment is not killed precisely at the deadline. Returned patches survive TTL for review until explicitly discarded. Registry tombstones reserve retired IDs; old results cannot target a newly created worker with the same ID.

## Runnable demo and regression checks

From the `bay/` module root, on the supported Linux/KVM host, build the normal Bay CLI and guest image first. The opt-in test below drives that CLI, creates its own private registry/home, enrolls a throwaway parent, and uses only synthetic guest files, a loopback TLS Git server and a fixture-only bearer. No workstation credentials, old experiment homes or personal repos are needed. Substitute actual absolute paths for the three inputs if yours differ.

```sh
mkdir -p -m 700 .build/wf-tmp
export TMPDIR="$PWD/.build/wf-tmp"
export GOCACHE="$PWD/.build/gocache"
GO="$PWD/.build/toolchain/go/bin/go"
"$GO" build -o .build/bay ./cmd/bay
BAY_WORKFLOW_BIN="$PWD/.build/bay" \
BAY_WORKFLOW_IMAGE="$PWD/.build/guest-image.tar" \
BAY_MSB="$PWD/../experiments/.lab/microtools/msb/msb" \
  "$GO" test -v -count=1 -timeout 8m -run '^TestWorkflowVM$' ./internal/workflow
```

The demo checks local bundle recovery, authenticated publication, replay refusal after both success and failure, one-commit sibling history, exclusions, selected WIP, binary patch return, stale-base refusal, explicit application, expiry, teardown and discard. It logs elapsed CLI timings, not credential material. Without setting the demo variables, `"$GO" test ./internal/workflow` runs the focused local tests including real HTTPS Git publication and non-fast-forward rejection; it does not start VMs.

Observed local Linux/KVM run (synthetic fixture, one 512 MiB parent and at most one 512 MiB worker): the five focused tests passed in 10.141 s, including the CLI/VM scenario in 10.08 s. One verified local checkpoint took 146 ms; strict-off returned the local receipt and refused publication in 143 ms with zero requests at the TLS server. Creating the worker took 916 ms, returning its result and removing its VM took 246 ms, and applying the reviewed patch took 185 ms. Changed selected WIP and changed HEAD with an identical tree were each rejected. Expired-worker GC took 186 ms. After an explicit cold switch to balanced, authenticated publication took 189 ms; repeating the attempted ref made no further request. The run stopped the parent, removed its VM and deleted the disposable registry. These are single observations, not throughput or latency guarantees.
