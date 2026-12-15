# Bay

[![Bay — a private workspace for each project. Two guests sit on separate disks.](docs/media/project-berths.svg)](https://raw.githack.com/shahzadlone/notes/main/notes/bay/index.html)

**Give an agent a project, not your home directory.** Bay keeps a project’s checkout, tools and agent history together. Detach for lunch, stop to free memory, or come back tomorrow and open the same workspace from any terminal.

[**Open your first project**](#open-your-first-project) · [**Interactive guide**](https://raw.githack.com/shahzadlone/notes/main/notes/bay/index.html) · [Operator guide](docs/getting-started.md) · [Roadmap](PLAN.md#approved-workspace-first-roadmap)

## A day in Bay

Once you've enrolled a project called `buoy`, run these **on the host**. Use an ordinary terminal or a Herdr pane. No separate picker is required.

```sh
bay -i                # See running and stopped projects, Git changes and commits ahead
bay open --id buoy    # Attach to a running terminal or reopen the saved disk
# Detach with Ctrl-b, then d. Work keeps running.
bay stop buoy         # End guest processes, keep the files
```

Prefer `cd project && bay`? [Bind a folder](docs/getting-started.md#first-project-on-this-laptop) as a shortcut. Bay opens the guest’s checkout; **it does not mount or sync that folder**. Prefer a tree of shortcuts across different tools? [Session Map](https://github.com/shahzadlone/session-map) opens the same Bay by ID. You can also use `bay list` without the interactive dashboard.

## What works today, and what’s next?

A **workspace** is the project you return to. A **barrier** is what separates its processes from your machine. Today Bay uses one barrier: a Linux microVM powered by microsandbox. The goal is to let you change protection without starting the project over.

| Decision | Available today | Planned experience |
| --- | --- | --- |
| What can the agent reach? | Separate guest kernel, private home and disk. Network off by default. | [Choose a barrier](docs/design/workspace-contract.md) that meets your requirements. Try a lightweight Linux process sandbox first for everyday work. Never silently downgrade. |
| Where do edits land? | In the guest, not your host checkout. | **Live Mode — Original Workspace** edits the host folder directly. **Draft Mode — Copy Workspace** keeps changes private until you review and **Apply** them. **Absorb** brings selected changes the other way. |
| How do I recover? | Persistent files, verified Git bundles and encrypted cold exports. | [Workspace history](docs/design/checkpoints.md) with a protected starting point, three rolling saves by default, a save before graceful Stop and optional session recovery. |
| What happens when I rejoin? | Open the configured shell or agent. Multiple attached clients can type. | [One controller](docs/design/console.md) per terminal, with Watch, Request control and Open separate shell. |
| What does it cost? | Fixed guest memory and disk ceilings; a sparse disk can grow within its limit. | [Process isolation](docs/design/process-pilot.md) with ordinary host allocation and optional shared resource limits. No fixed concurrency promise. |

**Explore the design.** Try the [checkpoint timeline](https://raw.githack.com/shahzadlone/notes/main/notes/bay/index.html#history) or [how DefraDB helps two workspaces share a change](https://raw.githack.com/shahzadlone/notes/main/notes/bay/index.html#defradb). Explore the [barrier switcher](https://raw.githack.com/shahzadlone/notes/main/notes/bay/index.html#switcher), [tool comparisons](https://raw.githack.com/shahzadlone/notes/main/notes/bay/index.html#tools) and [command guide](https://raw.githack.com/shahzadlone/notes/main/notes/bay/index.html#commands). Browser previews use raw.githack.com. You can also [download the standalone HTML](https://github.com/shahzadlone/bay/raw/refs/heads/main/docs/design/product.html) and open it offline.

The [proposed integration](PLAN.md#defradb-integration-and-independent-pinc-port) uses DefraDB to search approved history and PINC for transport. Bay still decides what may be shared. Neither is required to run Bay today.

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

**3. Open an empty project.** No source URL, host folder or credentials are needed. With no `--entry`, Bay opens a guest shell. This example explicitly opens OMP in `/work/repo` in the current pane. Building the image and fetching the runtime used the host network; this guest has no egress and cannot call a hosted model.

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

## Documentation

| I want to… | Start here |
| --- | --- |
| Bring a real repo, choose my shell or resume OMP/Pi | [First project and agent setup](docs/getting-started.md) · [Images and sessions](docs/reference/guest.md) |
| See which projects need a commit or push | [Dashboard controls and Git status](docs/getting-started.md#which-workspaces-need-a-commit-or-push) — local observations, not a fetch from GitHub |
| Reuse settings without exposing my home | [Profiles](docs/reference/profiles.md) · [Network and service grants](docs/reference/network.md) · [Host trust boundary](docs/operator-boundaries.md) |
| Save work, delegate or switch machines | [Git checkpoints and workers](docs/reference/workflows.md) · [Encrypted backup, fork and move](docs/reference/transfer.md) |
| Check capacity and reliability | [Runtime limits](docs/reference/runtime.md) · [Measured acceptance](docs/acceptance.md) · [Local release checks](docs/release-check.md) |
| Contribute to the next implementation | [Modular delivery plan](PLAN.md#modular-delivery-contract) · [Engineering decisions](PLAN.md#engineering-decisions-and-verification-gates) · [Workspace contract](docs/design/workspace-contract.md) |
