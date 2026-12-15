# Bay

![Bay: two harbor workspaces, each standing on a separate private disk.](docs/media/project-berths.svg)

Run a coding agent in a **project-private Linux microVM** without leaving your terminal. The checkout, uncommitted edits and agent history live on the guest disk. Stop the VM to free memory; open it again to return to the project. Neither your host checkout nor your home directory is mounted.

[First project](#open-your-first-project) · [Operator guide](docs/getting-started.md) · [Trust boundaries](docs/operator-boundaries.md)

## What survives a stop?

![Bay creates tide-mark inside a guest, stops and starts the VM, then finds the untracked file.](docs/media/cold-restart.gif)

The file survives; the process does not. This is a typeset recording of real `bay` commands and their output against a disposable, network-off VM, not a model session. `??` is Git reporting an **untracked** file: no commit, push or host mount was needed.

<details>
<summary>Read the command transcript</summary>

```console
$ bay exec buoy -- pwd
/work/repo
$ bay exec buoy -- touch tide-mark
$ bay stop buoy
$ bay start buoy
$ bay exec buoy -- git status --short
?? tide-mark
```

</details>

## Open your first project

On **Linux x86-64**, you need access to `/dev/kvm`, Go 1.24+, Make, `/usr/bin/git`, `/usr/bin/zstd` and [space for the guest disk](docs/reference/runtime.md). Run these commands from the repository root as an ordinary user.

**1. Prepare the guest image.** A clone does **not** include a bootable image. With your own Linux/amd64 BuildKit builder, create the Docker-save archive below. The `omp` target includes OMP; a plain shell image does not. **No Docker installed?** Use the [rootless BuildKit instructions](docs/reference/guest.md#without-docker) to produce the same kind of archive; do not install a privileged daemon for Bay.

```sh
mkdir -p .build
docker buildx build --platform linux/amd64 --target omp -f images/Containerfile \
  -t bay-guest:local --output type=docker,dest=.build/bay-clean.tar .
```

**2. Prepare the host.** Build the CLI, fetch the checksum-pinned microsandbox runtime and firmware, then register the image by digest. Rerunning the installer verifies the installed pair without downloading it again. Neither Docker nor BuildKit is needed to run the guest.

```sh
make build
sh scripts/runtime.sh
export BAY_MSB="$PWD/.build/runtime/msb"
export PATH="$PWD/bin:$PATH"
bay init
image=$(bay image add .build/bay-clean.tar)
```

**3. Open an empty project.** No source URL, host folder or credentials are needed. This opens OMP in `/work/repo` in the current pane. Building the image and fetching the runtime used the host network; this guest has no egress and cannot call a hosted model.

```sh
bay enroll --image "$image" --network off --entry omp buoy -- --offline
bay open --id buoy
```

Detach with `Ctrl-b`, then `d`. Back at the host prompt, `bay stop buoy` stops the VM; `bay open --id buoy` returns to it. For a real checkout, [enroll from an HTTPS repository or a reviewed Git bundle](docs/getting-started.md#first-project-on-this-laptop). A bound host folder is just a shortcut: type `bay` there to open the same guest.

## Know what you are carrying

- **Agent history:** OMP and Pi resume an exact native session ID when its saved history exists. Codex and Claude can be launched as configured commands in a suitably equipped image; Bay does **not** promise exact conversation resume for them. [Guest tools and sessions](docs/reference/guest.md#native-sessions)
- **Configuration and permissions:** The image supplies tools; an optional [profile](docs/reference/profiles.md) supplies reviewed non-secret files. Network is off by default. `balanced` admits explicitly granted broker routes; `open` permits public traffic. Grants do not travel with a restored disk. [Network policy](docs/reference/network.md)
- **Recovery:** A Git checkpoint is not a copy of a guest disk, and a guest agent can delete its own work. Keep an independent encrypted backup with a separately stored recovery key. [Export, fork or move a stopped project](docs/reference/transfer.md)

**Trust boundary:** Bay isolates a guest from host files, not from the operator who controls its VM. Root or an unrestricted process running as your host user can still access the registry and keys. Trust the host, runtime and chosen image; use a [separate OS identity](docs/operator-boundaries.md) for a mixed-trust desktop.

## Go further

- [Interactive product specification](docs/design/product.html) — download and open in a browser to explore workspace modes, isolation choices, recovery and the proposed DefraDB collaboration workflow. Examples are illustrative, not live sessions.

- [Git dashboard](docs/getting-started.md#which-workspaces-need-a-commit-or-push) — run `bay -i` or `bay list` to see GitHub or Git, dirty files and commits ahead/behind the local upstream reference. Stopped workspaces show their last observation without booting. [Full console design](docs/design/console.md).

- [Workspace roadmap](docs/design/workspace-contract.md) — proposed barrier selection, Live Mode (Original Workspace) and Draft Mode (Copy Workspace), reviewed Apply to a local folder, recovery history, protected inputs and cross-workspace sharing. [Linux process comparison](docs/design/process-pilot.md) is experimental, not a shipped runtime.

- [Operator guide](docs/getting-started.md) — bind a folder, select an entry program, back up a project or open one through the optional Session Map picker.
- [Checkpoints and workers](docs/reference/workflows.md) — capture a working tree or hand selected changes to a disposable guest.
- [Acceptance report](docs/acceptance.md) — what was exercised and on which hardware.
- [Local release check](docs/release-check.md) — build both static binaries, check recovery and run the software gate without accessing personal state. Hardware and operational sign-off are separate.
