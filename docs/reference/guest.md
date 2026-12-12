# Guest, terminal, and tool images

`/usr/local/bin/bay-guest` runs inside a Bay VM. Every user command has a private `/home/dev` and checkout `/work/repo`. The helper creates the guest directories if needed, then drops root and supplementary groups before invoking Git, the profile installer, a shell or harness (uid/gid 1000). The host checkout, HOME, multiplexer socket and authentication environment are not inputs. VMware-style disk snapshots and Git checkpoints are different: a Git checkpoint is **not** a backup of the home, staged-only changes or a conversation.

## Control protocol

Supply argv, not shell text. Use a non-TTY byte stream for data commands. Use an actual PTY only for `attach`/`open` or an explicitly interactive `exec`.

| `bay-guest` command | Effect |
|---|---|
| `init [HTTPS_URL]` | Reads a standalone Git bundle (with checkoutable HEAD) from stdin, clones in a new directory and publishes the checkout without replacing an existing one. Removes the temporary origin, or sets the supplied credential-free HTTPS origin. No fetch. |
| `profile-apply DIGEST` | Applies only a profile whose verified digest matches the controller's expectation. The bare form validates the bundle's own integrity; the controller should always pass its pinned digest. |
| `configure` | Reads one strict JSON object from stdin (≤64 KiB). `mode` is `none`, `shell`, `exec`, `omp`, or `pi`. `argv` is a JSON string array, not shell syntax. `cwd` defaults to `/work/repo`; it must resolve to an existing directory under that checkout. A live terminal cannot be reconfigured to a different entry. |
| `ensure` / `attach` | `ensure` creates at most one named guest `tmux` session, without waiting for user input. `attach` connects a real terminal to it; it never restarts a vanished harness. `none` is special: ensure does nothing, attaching explicitly starts a manual shell. `open` combines creation and attachment. `Ctrl-b d` detaches, leaving the guest terminal running. |
| `exec -- PROGRAM ARG…` | Runs independent argv directly, in the checkout; no auto-started agent or login. |
| `inspect` | One JSON object: `initialized`, `mode`, `live`, `pane` (e.g. `%0`), `cwd`, `head` (commit), `conversation` (verified native UUID or empty). No terminal contents, model auth, or transcript text. |
| `capture` / `quiesce` | Save current pane cwd and native identity; quiesce also ends the terminal. Native agents receive SIGTERM to flush private state. If they don't shut down, the operation fails rather than declaring the disk quiet. A cleanly stopped never-materialized generated session can reopen using the same UUID. A missing previously verified or explicitly selected history cannot silently become an empty one. |
| `checkpoint-state` / `checkpoint` | First prints `HEAD TREE` for the temporary working-tree index. Second emits a standalone bundle: one snapshot commit, parented to the captured HEAD, with `main` and `HEAD` pointing to it. Includes tracked and nonignored untracked changes on disk. Does **not** change HEAD, refs or the real index; Git may write objects. Does not include other branch tips or ignored files. |
| `worker-tree [FILE…]` / `worker-seed [FILE…]` | Tree ID or standalone bundle for the parent's HEAD tree with exactly the selected worktree paths overlaid. The seed is an **orphan commit**, not parent history, repository configuration or home. Selection is literal, including deletions; directories, symlinked parents, `.git`, ignored files and traversal are rejected. Tracked secrets already committed to HEAD remain tracked: review the base before disclosure. |
| `worker-patch BASE_OID` / `worker-apply TREE_OID -- [FILE…]` | Binary-safe Git diff of the worker's current worktree against its exact base, or consume that patch from stdin. Recheck the parent's selected seed tree and apply with `--index` against a refreshed, disposable index so touched unselected files must still match. The actual index remains untouched. |
| `relay` | Guest-side, localhost-only service for the host-controlled policy broker. Never a general-purpose host execution interface. See the network reference for policy and activation. |

Bundle/patch input is capped at 1 GiB. A guest `tmux` server uses only `/home/dev/.bay/tmux.sock`. A shell that exits is not a resumable process. An `exec` entry runs once per configuration and leaves output visible in a manual shell. After cold reopen the shell reports that the entry was already started: it does **not** rerun an arbitrary command even if it was interrupted. To deliberately replay, quiesce and use `reset-entry`, then `ensure`. Example configuration: `{"mode":"exec","argv":["/bin/echo","a single argument"],"cwd":"/work/repo"}`.

## Native sessions

`{"mode":"omp","argv":["omp","--offline"],"cwd":"/work/repo/sub"}` launches the pinned OMP using a full new UUID (`--session-id`). Bay observes the [native per-terminal pointer](https://github.com/can1357/oh-my-pi/blob/v19.4.11/packages/coding-agent/src/session/session-paths.ts), including an interactive `/new`, and validates the transcript's native session header (after its optional title slot). Cold resume uses `--resume` with the exact guest file, **not** `--continue`, “newest”, or a replayed prompt. Actual foreground cwd is captured separately. Quiesce via the controller before stopping the VM; a power cut cannot capture a last-second cwd change.

Pi 1.9.1 uses the same generated-ID model. A guest-only [Pi lifecycle extension](https://github.com/earendil-works/pi/blob/v1.9.1/packages/coding-agent/docs/extensions.md) records the active UUID on startup/switch/fork. The adapter supplies its private session directory and resumes with `--session EXACT_FILE`. For either adapter, `configure` accepts `"conversation":"<full-lowercase-uuid>"`; a missing, duplicated or mismatched transcript fails closed. Changing kind clears the old kind's active ID; the controller can select a saved per-harness ID/cwd. Merely showing an empty UI is not evidence of a materialized conversation or a model turn.

Exact presets accept explicit model/provider/thinking options and `--offline`; OMP also accepts `--auto-approve`, Pi `--approve` (a **guest** trust choice). The helper owns session/resume/storage arguments. Use `exec` for arbitrary harness options; it does not claim native continuation. No login token is installed. Codex/Claude are custom-argv programs here, not verified exact-resume adapters.

## Standalone build (no lab checkout)

From `bay/`, with a user-controlled Linux/amd64 BuildKit builder:

```sh
mkdir -p .build
# --target shell omits OMP. --target omp adds upstream's MUSL executable.
docker buildx build --platform linux/amd64 --target omp -f images/Containerfile \
  -t bay-guest:local --output type=docker,dest=.build/bay-clean.tar .
sha256sum .build/bay-clean.tar
```

Use **Docker-save tar** (not an OCI index or a rootfs-only tar) for `bay image add`. No daemon/socket is required by Bay itself. The Containerfile pins Linux/amd64 manifests for Go 1.26.11 and Alpine 3.23, fetches the exact Alpine artifacts in `images/{apks,git-apks,cxx-apks}.sha256`, verifies SHA-256 and then installs with Alpine's package signatures and network disabled. `cmd/bay-guest` builds without module downloads; only the allowlisted build files enter the context. The default target is the shell image. The `omp` target adds the digest-pinned [19.4.11 musl release and license](https://github.com/can1357/oh-my-pi/releases/tag/v19.4.11). Retain the resulting image's actual byte digest and archive for restoration; this is not an instruction to rebuild an existing project's base in place.

### Without Docker

Use an ordinary Linux/amd64 account already allowed to create unprivileged user namespaces, with subordinate UID/GID ranges and working `newuidmap`/`newgidmap`. Put `buildctl`, `buildkitd` and `buildkit-runc` from the verified [BuildKit Linux/amd64 release](https://github.com/moby/buildkit/releases/tag/v0.35.2) and `rootlesskit` from the verified [RootlessKit x86-64 release](https://github.com/rootless-containers/rootlesskit/releases/tag/v3.4.0) on `PATH`. They can live in a private directory. No Docker socket, registry login, system service or KVM is needed to build.

From the repository root, use BuildKit's upstream **daemonless launcher** (a separate script, not in the binary archive). It starts a temporary rootless worker for one build and stops it on exit. Give it a private build cache, disposable socket directory and empty environment so it neither contacts an existing worker nor reads your Docker config:

```sh
(
  set -eu
  umask 077
  mkdir -p .build/rootless-home
  helper=.build/buildctl-daemonless.sh
  curl -qfLsS --proto '=https' --proto-redir '=https' -o "$helper" \
    https://raw.githubusercontent.com/moby/buildkit/v0.35.2/examples/buildctl-daemonless/buildctl-daemonless.sh
  echo "680e47bc3db72d10b092d41057575b60ec5fc0d6e784bb765cff8f6a7e3e5f6a  $helper" | sha256sum -c -
  run=$(mktemp -d /tmp/bay-build.XXXXXXXX)
  trap 'rm -rf -- "$run"' EXIT
  env -i HOME="$PWD/.build/rootless-home" XDG_RUNTIME_DIR="$run" PATH="$PATH" \
    USER="$(id -un)" BUILDKITD_FLAGS='--oci-worker=true --containerd-worker=false' \
    BUILDCTL_CONNECT_RETRIES_MAX=40 sh "$helper" build --frontend dockerfile.v0 \
    --local context=. --local dockerfile=. --opt filename=images/Containerfile \
    --opt platform=linux/amd64 --opt target=omp \
    --output type=docker,name=bay-guest:local,dest=.build/bay-clean.tar
)
```

The cache in `.build/rootless-home` is only for build inputs/layers. To discard it after the worker exits, use `rootlesskit rm -rf -- "$PWD/.build/rootless-home"` as the same user (layers may contain subordinate IDs). Keep `.build/bay-clean.tar`. If the host disallows rootless workers, build on another trusted Linux/amd64 machine and transfer the archive plus its independently checked SHA-256. Don't relax host protections for this build.

### Optional guest-native programs

A tar export does **not** load `bay-guest:local` into a builder. With your own Docker engine and its default (Docker-driver) builder, explicitly load the trusted archive first. A remote or container-driver builder cannot see that engine's local tags; there, set `BASE` to a trusted immutable image reference the builder can actually resolve. Build from the restricted `images/` context, selecting exactly one:

```sh
docker image load --input .build/bay-clean.tar
docker buildx build --builder default --load --platform linux/amd64 -f images/Containerfile.optional \
  --build-arg TOOL=pi --build-arg BASE=bay-guest:local -t bay-pi:local images/
docker image save --output .build/bay-pi-clean.tar bay-pi:local
```

`TOOL=pi|codex|claude` selects [Pi 1.9.1](https://github.com/earendil-works/pi), [Codex 0.177.1](https://github.com/openai/codex) or [Claude Code 2.1.341](https://www.npmjs.com/package/@anthropic-ai/claude-code). `images/optional/*/package-lock.json` pins package versions, artifact integrities and upstream license declarations, including native platform packages; the exact Alpine Node builder is digest-locked in the template. The install phase is a networked, explicit image build, not a package install at project open. Review third-party package scripts and terms first. No credentials, subscription, provider or model are implied. Claude's package carries vendor-specific terms; do not treat it as MIT or redistribute it by default. Installed package notices remain under `/opt/bay-harness/node_modules/`.

### Standalone verification

Rootless BuildKit 0.35.2 and RootlessKit 3.4.0 built the `omp` target from public inputs with the pinned Dockerfile frontend. No Docker, KVM during the build, or lab image was used. The Docker-save archive was 185,558,528 bytes (SHA-256 `5471bc948a0e42013c9d023a382667f3f307ab79a307c281d413b2b9b4edb52b`; this identifies the measured build, not a universal rebuild hash).

In a fresh private registry, the README's network-off enrollment reached a real OMP 19.4.11 terminal at `/work/repo`. UID/GID 1000, detach, a guest write and stop succeeded. The next cold open was refused at 1.02% host memory PSI; the final census was stopped. No model turn, cold continuation of this build, Docker CLI invocation or optional npm build is claimed by this trial.

## Reproducible offline integration fixture

This offline fixture is separate from the standalone BuildKit recipe above. Requires Linux/amd64, Python ≥3.11, Go **1.27.5** at `.build/toolchain/go`, the approved `microtools/msb-image.tar` under the [fixture root](../acceptance.md) (SHA256 `043a273fab91284ab21990461aa916e53c37b0b405030602d995c983774007c5`), and the locked APKs. The default fixture root relative to the Bay checkout is `../notes/experiments/bay/local/fixtures`; set `BAY_E2E_FIXTURES` to an absolute path to use a different private store. The builder uses the lab Alpine base and only an allowlist of the OMP executable/wrapper and its loader/libraries. It excludes lab repositories, bundles, models, control scripts, socat and Herdr. Git is native Alpine Git including its HTTPS client. No files from a real home enter any layer.

```sh
images/fetch-inputs.sh --pi  # explicit one-time HTTPS acquisition; omit --pi for base only
images/build.py              # offline: .build/guest-image.tar, tag bay-guest:local
images/build.py --pi         # offline: .build/guest-pi-image.tar, tag bay-pi:local
sha256sum .build/guest{,-pi}-image.tar
images/test-guest.sh         # needs pinned msb/firmware, KVM, jq, Git, Python, private /tmp
images/test-guest.sh pi
```

The second fixture installs [Pi's complete upstream Linux/x64 release](https://github.com/earendil-works/pi/releases/tag/v1.9.1), SHA256 `14ec898a01f6d0b7ab5a7ce4f91727a34f643ad4061bf1da33bdf3b9a0b242a0`, without an npm install. All runtime/package notices supplied by these recipes stay on guest disk. Exact upstream notices are in `images/licenses/` and `/usr/local/share/licenses/bay/`; the fixture also exports the signed APK metadata's `license`, upstream URL, origin, version and recipe commit under `/usr/local/share/licenses/bay/apks/`. The distribution package sources and build recipes are available from [Alpine aports](https://gitlab.alpinelinux.org/alpine/aports); Vim's distributed license is in its runtime `doc/uganda.txt`. The lab fixture is for local verification, not a license grant to redistribute the original lab libraries. Retain source/offers and all applicable third-party notices when distributing a derived image.

**Verification performed:** private v0.8.4 `msb` VMs, no guest network, synthetic Git bundle only. Verified uid/gid 1000, Vim edits, a real PTY showing an exited `echo`, no repeat on reopen, resize propagation from 91 to 109 columns with guest tmux TERM, shell dedup/cwd capture, native OMP `/new` and cold continuation. Verified Pi `--version` 1.9.1, displayed the selected older of two synthetic native histories before and after cold boot, and refused to start after its selected history was removed. No model call or provider was needed for these tests. Guest Go tests also exercise binary worktree patch transfer, index preservation and stale seed rejection.
