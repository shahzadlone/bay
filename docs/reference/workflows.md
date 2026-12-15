# Checkpoints and disposable workers

Use `checkpoint` to save a Git working tree. Use `worker create` to give a sibling VM a **different**, deliberately smaller input; use `worker result` to take back a patch without changing the parent. Both read a **running** project. Start a stopped parent with `bay exec P -- true` or `bay open --id P`. Pause competing editors, builds and Git operations during capture or apply: an operator lock serializes Bay commands, not processes already running in a guest.

## Checkpoint

This is the current **Git bundle** command. Stopping a guest does not run it. The [workspace timeline, automatic stop checkpoints and retention settings](../design/checkpoints.md) are design targets, not options for this command. For the private home and conversations, [export a stopped guest](transfer.md).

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

### Optional recurring checkpoints

```sh
bay checkpoint --id app --if-changed          # local only
bay checkpoint --id app --status              # JSON, also works when stopped
```

`--if-changed` opts **this project** into one tick. A stopped project stays stopped. The project lock serializes a tick with start, stop, and policy changes. In a running guest the `checkpoint-state` helper computes the same parent commit and working-tree object ID a checkpoint would use: edits, deletes, file modes, symlinks, nonignored new files and HEAD changes count; file timestamps, ignored untracked files and the synthetic commit's timestamp do not. An unchanged tick does not rebuild the bundle, read a credential or contact the server. Changed ticks keep independent local bundles; the controller checks the captured bundle's actual tree and parent rather than assuming the guest was static during capture. Older images without `checkpoint-state` refuse this mode rather than assuming no change.

To **also** authorize changed checkpoints to a specific private Git repository, select the project, full credential-free HTTPS URL and explicit private-WIP ref prefix together. This is standing authorization of the project's Git content, **including future nonignored files and reachable history**, not approval of individual paths. Audit tracked files, ignores and destination ACLs before enabling. `.gitignore` does not make previously tracked secrets private. Do not use the timer for a repository whose disclosure scope you cannot approve. It does not archive the guest's home, ignored untracked files or harness state.

```sh
bay checkpoint --id app --if-changed \
  --push-url https://github.com/OWNER/PRIVATE-REPO.git \
  --approve-prefix refs/heads/bay-wip/app/autosave- \
  --github-token-stdin < /absolute/private/operator/app.token
```

The prefix must be under `refs/heads/bay-wip/ID/`, with one slug ending in `-` and room for the generated suffix (maximum prefix slug length 23). Each changed state gets a durable increasing sequence; each published ref adds that fixed-width sequence and a random 96-bit suffix, not a mutable `main`, default branch or shared `latest` ref. The client never force-pushes or deletes previous saves. A ref **does not** grant privacy on a public repository. Use an independently owned private repository; protect normal branches and constrain the token/ref on the server. `--github-token-stdin` uses Git HTTPS Basic authentication (`x-access-token` and the supplied token), including GitHub App installation tokens; `--bearer-stdin` remains available for servers accepting HTTP bearer auth. Supply only one. No credential goes into project metadata, service argv, a guest, or the push receipt.

**No upload queue.** Strict-off saves locally and returns success without allocating a ref. Re-enabling the network does not upload that state on the next unchanged tick. A local-only state also isn't retroactively sent after adding `--push-url`. An interrupted or rejected push does not lose the local bundle or retry unchanged content: further unchanged ticks report the missing confirmation, and a *new changed state* may be published to a different ref. Use `bay checkpoint --id app --status` to see `sequence`, `bundle_sha256`, `publication`, the current attempted ref, and `last_confirmed` with its own URL, ref and bundle digest. `not-attempted` means the local capture didn't reach push intent; `attempted-unconfirmed` means inspect the remote. Only `confirmed` is an acknowledged upload. To deliberately publish the current state separately after inspection, use the one-shot `--approve-ref` form with a fresh ref.

Checkpoints cover the sampled state, not every keystroke: for work that must survive stopping before the next tick, run an authorized tick explicitly before `bay stop`. Keep an external copy of confirmation receipts. Local bundles and remote WIP refs accumulate; review retention and available space independently. Bay does not prune confirmed backups on a timer.

#### External systemd user timer (nothing installed by default)

The [service](../../examples/autosave/bay-autosave@.service) and [timer](../../examples/autosave/bay-autosave@.timer) run **local only** every five minutes while the operator's user manager is running. From the `bay/` module root, first review them and substitute the absolute Bay/MSB executable paths and private `BAY_HOME` belonging to the intended controller identity. Never point these at a legacy agent's writable registry. Then, as that operator:

```sh
unitdir="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
install -d -m 700 "$unitdir"
install -m 600 examples/autosave/bay-autosave@.service examples/autosave/bay-autosave@.timer "$unitdir/"
systemctl --user daemon-reload
systemctl --user enable --now bay-autosave@app.timer
systemctl --user list-timers bay-autosave@app.timer
```

For remote saves opt in **per instance**: copy the reviewed [publish override](../../examples/autosave/publish.conf) to `$unitdir/bay-autosave@app.service.d/publish.conf`, not a template-wide drop-in. Replace the reserved `git.invalid` URL in your copy with the exact private repository; set the prefix to the approved project namespace. Provision the scoped token file separately at `%h/.config/bay-autosave/app.token` (owned 0600 inside a private 0700 directory, **outside `BAY_HOME`**); rotate it using the operator's secret manager. The drop-in requires systemd user `LoadCredential` and the `%d` credential-directory specifier; systemd opens the per-invocation credential as stdin. If credentials aren't supported, use a supervised operator-only stdin source or keep the timer local. Don't put the token in a unit, environment variable, manifest, shell argument or YAML. Reload after editing and inspect `journalctl --user -u bay-autosave@app.service` and the checkpoint status; disable with `systemctl --user disable --now bay-autosave@app.timer`. Stopping a timer does not cancel a push already in flight.

**Recover after losing the VM/controller.** Keep `last_confirmed.url`, `last_confirmed.ref` and `last_confirmed.git_commit` independently, or inspect private `bay-wip/ID/…` refs on the server with a trusted Git client. The local receipt's SHA-256 identifies a *bundle*, not a server Git commit. `git bundle list-heads /path/to/verified.bundle HEAD` also shows the expected Git OID. To recover a verified published ref without sharing any credentials with a guest, fetch only that ref under operator control, form a standalone bundle, then enroll it as a fresh ID with a separately retained tool image:

```sh
umask 077
recovery=$(mktemp -d)
git init --bare --template= "$recovery/repo.git"
git -C "$recovery/repo.git" -c core.hooksPath=/dev/null -c http.followRedirects=false \
  fetch --no-tags --no-recurse-submodules "$PRIVATE_HTTPS_URL" "$CONFIRMED_REF:refs/heads/recovered"
git -C "$recovery/repo.git" symbolic-ref HEAD refs/heads/recovered
git -C "$recovery/repo.git" bundle create "$recovery/restore.bundle" HEAD refs/heads/recovered
bay enroll --network off --image "$IMAGE_SHA" --repo "$recovery/restore.bundle" --commit "$EXPECTED_GIT_OID" recovered-app
```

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
BAY_MSB="$PWD/.build/runtime/msb" \
  "$GO" test -v -count=1 -timeout 8m -run '^TestWorkflowVM$' ./internal/workflow
```

The demo checks local bundle recovery, authenticated publication, replay refusal after both success and failure, one-commit sibling history, exclusions, selected WIP, binary patch return, stale-base refusal, explicit application, expiry, teardown and discard. It logs elapsed CLI timings, not credential material. Without setting the demo variables, `"$GO" test ./internal/workflow` runs the focused local tests including real HTTPS Git publication and non-fast-forward rejection; it does not start VMs.

Observed local Linux/KVM run (synthetic fixture, one 512 MiB parent and at most one 512 MiB worker): the five focused tests passed in 10.141 s, including the CLI/VM scenario in 10.08 s. One verified local checkpoint took 146 ms; strict-off returned the local receipt and refused publication in 143 ms with zero requests at the TLS server. Creating the worker took 916 ms, returning its result and removing its VM took 246 ms, and applying the reviewed patch took 185 ms. Changed selected WIP and changed HEAD with an identical tree were each rejected. Expired-worker GC took 186 ms. After an explicit cold switch to balanced, authenticated publication took 189 ms; repeating the attempted ref made no further request. The run stopped the parent, removed its VM and deleted the disposable registry. These are single observations, not throughput or latency guarantees.

In the real-VM autosave extension of that fixture, the stopped tick took 3 ms and left the guest stopped. A strict-off capture took 171 ms without contacting the server; switching the project to balanced did not upload that earlier state. Two changed ticks took 207 ms and 194 ms and produced distinct ordered private refs whose original file bytes were recovered from the synthetic TLS server. An ignored-only change took 98 ms with no remote request. After a denied push the previous confirmed ref and commit stayed available, the new bundle remained local, and the next unchanged tick refused replay. The integrated scenario completed in 11.10 s. No public or real GitHub account was used; the example systemd units were not installed.
