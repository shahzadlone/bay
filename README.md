# Bay

Run a coding agent inside a **persistent, project-private microVM**, from a normal terminal or an existing Herdr pane. `bay` in a bound folder enters its guest checkout. `session-map` picks the same project without needing a host checkout. Neither command mounts the current directory or your home. The guest can delete its own code and sessions: keep an **independent encrypted backup**.

## First project on this laptop

Linux x86-64; accessible `/dev/kvm`, `/usr/bin/git`, `/usr/bin/zstd` and private disk space. No hosted sandbox subscription. Go 1.24+ to build. The prepared compiler, runtime and guest images are ignored build artifacts. On a **fresh source checkout**, build a Docker-save archive first using the [standalone image recipe](docs/reference/guest.md#standalone-build-no-lab-checkout), then use its path in `bay image add`. Start with a disposable project and synthetic configuration. From this `bay/` folder:

```sh
make build
# Fetch checksum-pinned msb v0.8.4 + firmware into .build/runtime, no system install.
# This workspace also supports offline installation: sh scripts/runtime.sh ../experiments/.lab/microtools/msb
sh scripts/runtime.sh
export BAY_MSB="$PWD/.build/runtime/msb"
export PATH="$PWD/bin:$PATH"
export BAY_HOME="${XDG_STATE_HOME:-$HOME/.local/state}/bay"
bay init
IMAGE=$(bay image add .build/guest-image.tar)   # verify out-of-band digest with --sha256 when importing elsewhere
mkdir -p "$HOME/bay-shortcuts/defra"          # empty shortcut, not a data volume
bay enroll --image "$IMAGE" --recipe examples/recipes/defra.json --bind "$HOME/bay-shortcuts/defra" defra
cd "$HOME/bay-shortcuts/defra"
bay                                            # same pane; native omp inside /work/repo
```

The example enroll explicitly fetches a public HTTPS repository **on the host**. Runtime guest egress defaults to `off`. No inference, Git fetch, or proxy from an offline guest. For an air-gapped enrollment: `git -C /trusted/checkout bundle create /private/seed.bundle HEAD --branches`, transfer that bundle independently, then `bay enroll --image "$IMAGE" --repo /private/seed.bundle --entry shell work`. A bundle contains history of the selected refs; inspect what you entrust to the guest. Nothing scans host repos, imports a live host conversation, copies your real dotfiles, or discovers provider credentials automatically.

Enrollment sets CPU, RAM and private root-disk capacity; `--disk-gib 2|4|8` is immutable for that disk. The Defra example requests 4 GiB. Plan for dependencies, build caches and independent backup space; this is not a host-volume mount or an in-place disk resizer.

`bay open --id defra` does not need a folder. Detach using guest tmux (`Ctrl-b`, then `d`); detaching is not stopping. `bay stop defra` quiesces the guest and keeps the disk. `bay start defra` cold-boots without launching the configured agent. `bay exec defra -- git status --short` runs as the guest developer. `bay owner`, `bay status defra` and `bay doctor` show writer identity, live guest evidence and discrepancies. Never `rm` backing disks as a lifecycle operation.

## Choose what starts

```sh
bay stop defra
bay entry --preset exec --cwd /work/repo defra -- echo 'hello world'
bay entry --preset none defra                  # open a manual shell, no harness
bay entry --preset omp defra -- --auto-approve # native exact-ID continuation, no --continue heuristic
# On an image with Pi installed, choose Pi's own remembered session:
bay entry --preset pi defra -- --approve
```

**OMP and Pi have native exact-session adapters.** Bay remembers their conversation IDs and directories independently. `bay entry --preset pi --resume-id UUID defra` selects an existing native conversation; missing history is an error, not a fresh session. `claude` and `codex` are configurable argv entries with guest-private state; exact continuation for those tools is not claimed. Tools are installed in the chosen image, **not shared with the host**. See the [guest/image reference](docs/reference/guest.md).

## Personalization and constrained network

Four separate things travel differently: **image** = tools and versions; **profile** = reviewed non-secret files; **disk** = private repo, edits, sessions and attachments; **grants** = host authority that never follows a restore. Maintain an allowlisted profile source outside the vault (selected `.vimrc`, skill markdown or tool config). Publish reviewed bytes and pin a digest or follow an operator-approved channel. A live attachment never reloads config behind a running agent. `bay profile-set defra @stable` queues a change; `bay profile-refresh defra` applies on a cold boot. Conflicts preserve edited files. `bay exec --no-refresh defra -- ...` is a repair escape from profile application, **not** from VM isolation. [Profile reference and commands](docs/reference/profiles.md).

For more than one laptop, an optional **signed channel** pins a public signing key and accepts only increasing, verified release sequences. Signed release files can move offline. The signing key does not belong in a guest or a project backup.

Set networking explicitly during enrollment, or `bay stop defra; bay set-network defra balanced`. A cold switch replaces the guest's network wiring while retaining the disk content; it never changes the host firewall. `off` refuses guest egress. `balanced` enables only approved host-broker routes over vsock (model/Git grants scoped to guest, endpoint, operation and expiry). `open` permits public traffic and is **not** a confidentiality guarantee. An agent authorized to send code to a model or Git remote can disclose that code. [Network and broker reference](docs/reference/network.md).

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

For a **move** instead, get `bay owner` from a separately initialized destination, use `bay move --to DEST_OWNER --key KEY --out FILE defra`, then `bay import --key KEY FILE` there. The source is retired; the destination starts *stopped and network-off*. Keep the recovery key off both the guest and its backup media. Do not copy `BAY_HOME/owner` and live runtime directories as a migration mechanism. A Git push is not a backup of notes, ignored files or attachments. See [portable transfer](docs/reference/transfer.md) and [checkpoint/worker commands](docs/reference/workflows.md).

Opt-in autosave uses `bay checkpoint --id defra --if-changed` from a trusted operator timer. It doesn't wake stopped guests. Remote publication requires an explicitly authorized private WIP destination; `off` cannot push. `bay checkpoint --id defra --status` distinguishes a local backup, an unconfirmed attempt and a confirmed remote ref. See the [workflow reference](docs/reference/workflows.md) before enabling unattended pushes.

## Trust boundary and limits

- Bay protects the **host from a guest**, not the host from another process already running unrestricted as the host user. Remaining host-side `omp --auto-approve` processes, a host shell binding, or root can still read your vault, Bay registry and keys. Move/retire those sessions or use a genuinely separate OS identity; `0700` is not a same-UID boundary.
- For mixed-trust desktops see the [separate-account and backup operating guide](docs/operator-boundaries.md). No installer creates users, installs a system service, grants KVM access, retires existing sessions, or configures a Git remote for you.
- Trust the controller, host/kernel/KVM, pinned microsandbox release, software image and your profile source. Exact hashes identify bytes, not their safety. No shared host checkout, Docker socket, general SSH agent, browser session, or vault mount. No claim of a hardware-independent or externally audited hostile multi-tenant boundary.
- A guest cannot protect its own state from its own agent. Keep off-machine backups, explicit Git review/push, and recovery drills. An offline move serializes cooperating registries, not hostile/cloned/rolled-back host identities. Active network/model permissions are never guaranteed safe because the tool has a brand name.
- Verification and hardware-dependent capacity: [acceptance report](docs/acceptance.md). Design rationale and independent planning notes: [PLAN.md](PLAN.md). Runtime and release pins: [backend reference](docs/reference/runtime.md).
