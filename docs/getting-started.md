# Running a Bay project

This page covers the **Go release**. For a separate Linux process Draft, see the [Rust preview guide](reference/rust.md) and [daily agent readiness](acceptance.md#daily-agent-readiness). Do not share a writable registry between versions. Read [operator boundaries](operator-boundaries.md) before working alongside unrestricted agents.

Run a coding agent inside a **persistent, project-private microVM**, from a normal terminal or an existing Herdr pane. `bay` in a bound folder enters its guest checkout. `session-map` picks the same project without needing a host checkout. Neither command mounts the current directory or your home. The guest can delete its own code and sessions: keep an **independent encrypted backup**.

This guide covers **the current CLI**. For the proposed Live and Draft modes, additional barriers and checkpoint timeline, see the [interactive product guide](https://raw.githack.com/shahzadlone/bay/refs/heads/main/docs/artifacts/product.html). The current shell default is `/bin/sh`; a recipe may select a different entry. Stop preserves the guest disk, not a new automatic checkpoint.

## First project on this laptop

Start with a disposable project and synthetic configuration. You need Linux x86-64, accessible `/dev/kvm`, `/usr/bin/git`, `/usr/bin/zstd`, private disk space and Go 1.24+ to build Bay. The compiler, runtime and guest image are not part of a source checkout. From the repository root, first follow the [standalone image recipe](reference/guest.md#standalone-build-no-lab-checkout) with its `omp` target to produce `.build/bay-clean.tar`. Then:

```sh
make build
# Fetch checksum-pinned msb v0.8.4 + firmware into .build/runtime, no system install.
# Offline alternative: sh scripts/runtime.sh /path/to/verified/msb-release-directory
sh scripts/runtime.sh
export BAY_MSB="$PWD/.build/runtime/msb"
export PATH="$PWD/bin:$PATH"
export BAY_HOME="${XDG_STATE_HOME:-$HOME/.local/state}/bay"
bay init
IMAGE=$(bay image add .build/bay-clean.tar)    # use --sha256 with an independently trusted digest for imports
mkdir -p "$HOME/bay-shortcuts/defra"          # empty shortcut, not a data volume
bay enroll --image "$IMAGE" --recipe examples/recipes/defra.json --bind "$HOME/bay-shortcuts/defra" defra
cd "$HOME/bay-shortcuts/defra"
bay                                            # same pane; native omp inside /work/repo
```

The example enroll explicitly fetches a public HTTPS repository **on the host**. Runtime guest egress defaults to `off`. No inference, Git fetch, or proxy from an offline guest. For an air-gapped enrollment: `git -C /trusted/checkout bundle create /private/seed.bundle HEAD --branches`, transfer that bundle independently, then `bay enroll --image "$IMAGE" --repo /private/seed.bundle --entry shell work`. A bundle contains history of the selected refs; inspect what you entrust to the guest. Nothing scans host repos, imports a live host conversation, copies your real dotfiles, or discovers provider credentials automatically.

Enrollment sets CPU, RAM and private root-disk capacity; `--disk-gib 2|4|8` is immutable for that disk. The Defra example requests 4 GiB. Plan for dependencies, build caches and independent backup space; this is not a host-volume mount or an in-place disk resizer.

For 50 saved projects you do **not** need RAM for 50 running VMs. Keep inactive projects stopped. A running guest has a fixed memory allocation and a fixed disk ceiling; actual host use can grow below those ceilings. Deleting a build cache frees room inside that guest but may not return blocks to the host. A backup restores the original disk size, not a larger one. If a project outgrows it, keep the old disk and verified backup while moving the checkout, reviewed local files and native session packs to a freshly enrolled larger project; verify before retiring the old one. See the [measured storage example](reference/runtime.md#what-actually-grows-or-shrinks).

`bay open --id defra` does not need a folder. Detach using guest tmux (`Ctrl-b`, then `d`); detaching is not stopping. `bay stop defra` quiesces the guest and keeps the disk. `bay start defra` cold-boots without launching the configured agent. `bay exec defra -- git status --short` runs as the guest developer. `bay owner`, `bay status defra` and `bay doctor` show writer identity, live guest evidence and discrepancies. Never `rm` backing disks as a lifecycle operation.

Before opening a cohort, `bay capacity defra` prints the **current** cold-boot resource decision for that project, including available RAM, disk, cgroup headroom and host memory pressure; a refusal returns a nonzero exit code. This is the launching process's resource view, not an estimate of safe session count. A live attach is different from a cold boot, and other work can consume capacity immediately afterwards. The [guarded desktop tests](acceptance.md#measuring-25-open-project-terminals-before-adding-inference) show why spare RAM alone is not enough.

![A stopped guest reopens with an untracked file intact.](artifacts/media/cold-restart.gif)

This recording shows a disposable, offline guest called `buoy`. Git reports `?? tide-mark` after a cold start: the untracked file survived without a commit or a host mount.

## Which workspaces need a commit or push?

Run `bay -i` (or `bay --interactive`) from any folder. For a plain terminal listing use `bay list`. Bay checks the workspace **inside each running guest**, never the host shortcut. A shell, OMP and Pi sharing that checkout share one Git status.

Use **↑/↓** or **k/j** to select, **r** to refresh, **Enter** to review opening the selected Bay and **y** to confirm. Opening may boot a VM or share input with another attached terminal. Detach with **Ctrl-b d** to return. **q** closes the dashboard without stopping any Bay.

| Example indicator | What it means |
|---|---|
| `GitHub · clean, in sync (local ref)` | No reported changes and the current branch matches its locally recorded upstream. |
| `GitHub · 3 dirty · 2 ahead, 0 behind` | Three paths have uncommitted work. Two commits on this branch are not in the recorded upstream. Committing alone won't send them. |
| `Git · clean · 0 ahead, 4 behind` | No worktree edits but the local branch is behind. Positive counts on both sides mean the histories diverged. |
| `Git · clean · no upstream` | No changes on disk, but push status is unknown. Detached HEAD, no commits and unavailable tracking information are also distinct from in sync. |
| `last: …` | Historical observation from enrollment or normal shutdown. The VM was not booted to check it. A GitHub seed alone is not a workspace inspection. |
| `Not Git` / `Git status unknown` | No checkout at the workspace root / could not safely establish its status. Neither is a clean bill of health. |

**Local comparison, not a GitHub check.** No fetch, push or login. The GitHub label identifies a configured GitHub remote, not necessarily the current branch's upstream or push destination. Other Git hosts and local repositories show Git. Ahead and behind compare only the checked-out branch with the last known remote-tracking ref. Remote changes since the last fetch, other branches and separate nested repositories are not covered. Inspect or fetch in the guest yourself when authorized, then refresh. Neither an in-sync indicator nor a checkpoint proves all work is backed up.

Dirty counts include staged, unstaged, conflicting and non-ignored untracked files; a path changed in both index and worktree counts once. Unsupported or failed inspections, including unsafe filter configurations, must not imply zero changes. The observation is advisory, not an authorization decision.

```sh
bay status defra           # JSON: git for this Bay alongside runtime and guest
bay list --git --json      # registry rows with git observations
bay list --json            # registry metadata only; no guest queries
```

Read `git.source` first: `guest` (running), `cached` (last seen), `enrollment` (GitHub source hint only), or `unknown`. `observed_at` is the UTC observation time, **not** a fetch time. Use `dirty` only for observed Git/GitHub checkouts; use `ahead` and `behind` only with `tracking: "tracked"`. No remote URL, path or commit message from the guest is needed in the report.

## Choose what starts

Enrollment defaults to a guest shell (`/bin/sh`) if you omit `--entry`. To change an existing project, stop it first. Choose **one** of these while stopped:

```sh
bay entry --preset shell defra                   # guest /bin/sh
bay entry --preset shell defra -- /bin/bash -i   # instead, if installed in the guest
```

Run `bay` in the bound folder. At the guest prompt, run `omp --auto-approve --continue` yourself if desired. OMP chooses the conversation in this case, not Bay. Exiting that manually started OMP returns to the guest shell. Detach with `Ctrl-b`, then `d` to keep the terminal running, including any foreground program.

Other entry examples:

```sh
bay stop defra
bay entry --preset exec --cwd /work/repo defra -- echo 'hello world'
bay entry --preset none defra                  # open a manual shell, no harness
bay entry --preset omp defra -- --auto-approve # native exact-ID continuation, no --continue heuristic
# On an image with Pi installed, choose Pi's own remembered session:
bay entry --preset pi defra -- --approve
```

**OMP and Pi have native exact-session adapters.** Bay remembers their conversation IDs and directories independently. `bay entry --preset pi --resume-id UUID defra` selects an existing native conversation; missing history is an error, not a fresh session. `claude` and `codex` are configurable argv entries with guest-private state; exact continuation for those tools is not claimed. Tools are installed in the chosen image, **not shared with the host**. See the [guest/image reference](reference/guest.md).

Resuming Pi does **not** log it into your host's OMP accounts. For a free local model or an approved API endpoint, use [`balanced` and the guest Pi provider example](reference/network.md#use-pi-191-without-giving-the-guest-a-credential). Only the broker needs the real upstream key. A desktop subscription is not automatically API credit.

### Bring an existing OMP conversation into its guest

A fresh Git clone does not contain the host's OMP journal. To move **one** existing conversation, stop the host agent cleanly and use OMP's own `session pack`. Review what you intend to disclose: the history, attachments and artifacts can contain credentials, tool output and private notes. A session pack is **not encrypted**. Do not put it in the project, Git, a shared `/tmp` filename or an agent profile.

Use a **newly enrolled guest** with the intended checkout and OMP installed. Do not unpack over a guest that already has histories or artifacts you want to keep. The target guest cwd must exist. From the trusted host, with `SESSION_FILE` and `SESSION_UUID` identifying the exact stopped source session:

```sh
umask 077
transfer=$(mktemp -d)
omp session pack "$SESSION_FILE" "$transfer/session.tar"
project=defra
guest_cwd=/work/repo
bay exec "$project" -- sh -ec 'umask 077; f=$(mktemp)
  cleanup() { rm -f "$f"; }; trap cleanup EXIT
  cat > "$f"; omp session unpack "$f" --cwd "$1"' sh "$guest_cwd" < "$transfer/session.tar" &&
bay stop "$project" &&
bay entry --preset omp --cwd "$guest_cwd" --resume-id "$SESSION_UUID" "$project" -- --auto-approve &&
bay open --id "$project"
```

Check the intended conversation and an attachment **before** retiring the original or removing the temporary pack. `--auto-approve` is optional and applies to the guest agent. This is explicit one-time disclosure, not a live sync: don't keep two agents writing divergent copies of the same conversation. It does not import host provider credentials or uncommitted host source changes. Review and transfer those changes separately. OMP 19.5.1 packs were exercised with guest OMP 19.4.11, a changed cwd and two competing sessions. For an untested version pair, rehearse with non-sensitive work first.

## Personalization and constrained network

An **image** supplies tools and versions. A **profile** supplies reviewed, non-secret files. The **disk** holds the private checkout, edits, sessions and attachments. **Grants** are host permissions and never follow a restore.

Keep an allowlisted profile source outside the vault (selected `.vimrc`, skill markdown or tool config). Publish reviewed bytes and pin a digest or follow an operator-approved channel. A live attachment never reloads config behind a running agent. `bay profile-set defra @stable` queues a change; `bay profile-refresh defra` applies it on a cold boot. Conflicts preserve edited files. `bay exec --no-refresh defra -- ...` bypasses profile application for repairs, not VM isolation. [Profile reference and commands](reference/profiles.md).

For more than one laptop, an optional **signed channel** pins a public signing key and accepts only increasing, verified release sequences. Signed release files can move offline. The signing key does not belong in a guest or a project backup.

Set networking explicitly during enrollment, or `bay stop defra; bay set-network defra balanced`. A cold switch replaces the guest's network wiring while retaining the disk content; it never changes the host firewall. `off` refuses guest egress. `balanced` enables only approved host-broker routes over vsock (model/Git grants scoped to guest, endpoint, operation and expiry). `open` permits public traffic and is **not** a confidentiality guarantee. An agent authorized to send code to a model or Git remote can disclose that code. [Network and broker reference](reference/network.md).

## Open from a tree instead of a checkout

The picker lives in the separate [Session Map repository](https://github.com/shahzadlone/session-map). Install its `session-map` executable separately on `PATH`. Bay does not require the picker; they communicate through the `bay` CLI and do not share a Go module.

```sh
session-map init
work=$(session-map add group Work)
session-map add --parent "$work" bay 'Defra DB' defra
session-map
```

Use arrows, `/` to search, Enter to open. The picker takes over its **current** pane, not your other Herdr sessions. Its portable map has no host launch commands. A machine-local, explicitly authorized **LOCAL UNCONFINED** target is an escape from isolation by design.

For a fresh machine, attach a public repository URL and SHA-256 of its recipe to the portable leaf; approve a matching recipe file locally. `session-map enroll --fresh ENTRY` is a deliberate fresh clone, not a fallback after a disk goes missing. `bay recipe ID` exports rebuild settings without host folder paths, credentials or conversation IDs. `bay plan ID` previews the next open without starting anything.

## Move, back up, or throw away a child

```sh
# Make the key ONCE, in a separate private directory; keep an independent recovery copy.
install -d -m 700 "$HOME/bay-recovery"
bay keygen "$HOME/bay-recovery/key"
bay stop defra
bay export --key "$HOME/bay-recovery/key" --out /backup/defra.bay defra
# On compatible hardware with the same verified runtime: a backup imports only as an explicit fork.
bay import --key /private/key --fork defra-recovered /backup/defra.bay
```

For a **move** instead, get `bay owner` from a separately initialized destination, use `bay move --to DEST_OWNER --key KEY --out FILE defra`, then `bay import --key KEY FILE` there. The source is retired; the destination starts *stopped and network-off*. Keep the recovery key off both the guest and its backup media. Do not copy `BAY_HOME/owner` and live runtime directories as a migration mechanism. A Git push is not a backup of notes, ignored files or attachments. See [portable transfer](reference/transfer.md) and [checkpoint/worker commands](reference/workflows.md).

Opt-in autosave uses `bay checkpoint --id defra --if-changed` from a trusted operator timer. It doesn't wake stopped guests. Remote publication requires an explicitly authorized private WIP destination; `off` cannot push. `bay checkpoint --id defra --status` distinguishes a local backup, an unconfirmed attempt and a confirmed remote ref. See the [workflow reference](reference/workflows.md) before enabling unattended pushes.

## Trust boundary and limits

- Bay protects the **host from a guest**, not the host from another process already running unrestricted as the host user. Remaining host-side `omp --auto-approve` processes, a host shell binding, or root can still read your vault, Bay registry and keys. Move/retire those sessions or use a genuinely separate OS identity; `0700` is not a same-UID boundary.
- For mixed-trust desktops see the [separate-account and backup operating guide](operator-boundaries.md). No installer creates users, installs a system service, grants KVM access, retires existing sessions, or configures a Git remote for you.
- Trust the controller, host/kernel/KVM, pinned microsandbox release, software image and your profile source. Exact hashes identify bytes, not their safety. No shared host checkout, Docker socket, general SSH agent, browser session, or vault mount. No claim of a hardware-independent or externally audited hostile multi-tenant boundary.
- A guest cannot protect its own state from its own agent. Keep off-machine backups, explicit Git review/push, and recovery drills. An offline move serializes cooperating registries, not hostile/cloned/rolled-back host identities. Active network/model permissions are never guaranteed safe because the tool has a brand name.
- Verification and hardware-dependent capacity: [acceptance report](acceptance.md). Design rationale and independent planning notes: [PLAN.md](../PLAN.md). Runtime and release pins: [backend reference](reference/runtime.md).
