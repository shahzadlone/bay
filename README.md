# Bay

![Bay — Give your agent a project, not your home directory.](docs/media/project-berths.svg)

A **Bay** is a workspace you can leave and reopen. It keeps your project files, private home, settings and saved agent conversations together. Run a shell, OMP, Pi or your own command.

[First open](#open-your-first-project) · [Configuration](#configure-a-bay) · [Commands](#command-reference) · [Interactive walkthrough](https://raw.githack.com/shahzadlone/notes/main/notes/bay/index.html) · [Install on Linux](docs/getting-started.md#first-project-on-this-laptop)

> **Product preview.** The screens and examples below illustrate the production workflow. The [current CLI](docs/getting-started.md) runs Linux microVMs with private checkouts. Guided setup, other barriers, Live editing and the recovery timeline are design previews.

## Two choices define a workspace

**Barrier — what can the agent reach?** Choose the lightest option that meets your requirements. Bay never silently switches to a weaker one.

| Barrier | Choose it for | Tradeoff |
| --- | --- | --- |
| **Process sandbox** | Everyday edits with local tools and on-demand RAM and disk | Shares the host kernel |
| **Rootless container** | A repeatable toolchain per project | Shares the kernel; writable mounts expose real files |
| **Sandboxed container** | Extra checks between programs and the host kernel | Some debuggers and builds need compatibility testing |
| **MicroVM** | A private Linux kernel and project disk | Boot time and guest resource limits |
| **Full VM** | A complete OS with its own services and devices | Larger images and more upkeep |

**Mode — which files change?** Even a separate kernel can’t protect files you let the agent overwrite.

- **Live Mode — Original Workspace:** edit the same files as your host editor. Changes and mistakes are immediate.
- **Draft Mode — Copy Workspace:** work in a persistent copy. Review changes before they reach the original.

## Open your first project

Run **`bay` on the host**, in your project folder or an ordinary Herdr pane. Here’s the guided first open for a folder with no binding:

```console
$ cd /projects/atlas
$ bay
No Bay linked to this folder.   Create new / Link existing / Cancel
> Create new
  Name        Atlas
  Barrier     Process sandbox
  Workspace   Draft Mode — Copy Workspace
  Network     Balanced · approved services only
  Start       Shell
  Source      /projects/atlas → private copy
> Review files and permissions → Confirm
  Saved       Beginning · protected
  Opened      Atlas · Draft
atlas $ omp --auto-approve --continue
```

Review the inventory **before copying**. A Draft can include local edits, untracked files and even ignored files. `.gitignore` does not keep secrets out. Choose **Link existing** instead if you already have a Bay.

A **binding** connects a folder to a stable workspace ID. Run `bay` again from that folder or a subdirectory. Bay finds the nearest binding, not a script in the repo. With several matches, select one or use `bay open --id "$id"`.

| When you type `bay`… | What happens |
| --- | --- |
| OMP is still running in a detached shell | Rejoin that terminal, including the foreground program. No second OMP process. |
| Another terminal has the keyboard | **Watch**, **Request control**, **Open separate shell** or **Cancel**. Highlight a choice to see what access it gives you. |
| The Bay is stopped | Reopen the saved workspace, then start the configured entry. A Draft is not recopied or applied. |
| The barrier or required shell is unavailable | Stop with an explanation. Never launch an unconfined host shell. |

**Shell is the default.** It comes from inside the selected environment, not the host’s `$SHELL`. Ctrl-C goes to the foreground program. Quit a manually launched agent to return to the shell. After a cold start, run OMP yourself again or configure an agent entry below.

## `bay -i` · Find work and resume

```sh
bay -i                  # Browse projects and their Git status
bay open --id atlas     # Open directly from any folder
bay stop atlas          # End processes from the host; keep the files
```

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/console.svg">
  <img src="docs/media/console.gif" alt="Bay Console preview: select Atlas, inspect two changed files and one unpushed commit, then reattach to OMP in its private Draft.">
</picture>

Use **↑/↓** to select a workspace and **Enter** to open it. **Detach** leaves jobs running. **Stop** releases runtime resources. The Git column compares against the last known upstream, not a live GitHub fetch.

## Configure a Bay

Bay keeps configuration **on the host, outside the checkout**. These are production-format examples, not files the current microVM CLI reads. For the current release use [entry presets](docs/getting-started.md#choose-what-starts) and [profiles](docs/reference/profiles.md).

**1. Set personal defaults** in `$BAY_HOME/defaults.toml` for new Bays:

```toml
schema = 1

[network]
mode = "balanced"   # Only approved service routes

[checkpoints]
frequency = "minimal"
retain = 3          # Rolling saves; protected and pinned points are extra
```

**2. Customize Atlas** in `$BAY_HOME/workspaces/<uuid>/bay.toml`. Bay assigns the UUID at creation. This example follows an approved profile, limits outgoing edits and keeps more history.

```toml
schema = 1
id = "7fe52cde-0919-45e6-9220-3c1c38a7d122"
name = "Atlas"
profiles = [{ id = "rust-daily", follow = "stable" }]

[workspace]
mode = "copy"                      # Draft
seed = "copy"
source = "/projects/atlas"
apply_target = "/projects/atlas"
apply_paths = ["src/", "tests/"]   # Only these paths can go back

[barrier]
select = "auto"                    # Must meet every requirement below
require = ["project-only-writes", "private-home", "restricted-reads", "descendants", "mediated-egress"]

[entry]
kind = "shell"                     # Replaces any inherited agent entry
cwd = "project:/"

[checkpoints]
retain = 10

[lifecycle]
on_detach = "keep"                 # Leave running jobs alone
on_empty = "stop"                  # Stop after the last workload exits
idle_shutdown_minutes = 0          # No idle timer

[updates]
approval = "per-bay"
```

**3. Prefer OMP on open?** Replace the entire `[entry]` block, don’t append another one. This asks Bay to resume the selected conversation by ID, rather than asking OMP to pick the latest with `--continue`.

```toml
[entry]
kind = "omp"
argv = ["omp", "--auto-approve"]
cwd = "project:/"
resume = "exact"
on_live = "attach"
on_exit = "shell"   # Return to a shell on normal exit, not on launch failure
```

**4. Check what wins.** Built-ins → accepted personal defaults → profiles in order → workspace overrides. A **profile** bundles reusable settings and reviewed files. `bay.lock` records the accepted revisions. Changes to a followed profile are detected automatically but await review by default. No configuration can override a host denial.

```console
$ bay config explain checkpoints.retain
10  workspace bay.toml    overrides 3 from defaults.toml
$ bay plan
Atlas · Draft · balanced · OMP · attach if running
```

For **Live** at creation, use `[workspace]` with `mode = "original"` and `source` only. Don’t change a running Draft by editing its mode or root. [Configuration and profile examples](docs/design/workspace-contract.md#global-and-workspace-overrides) · [Lifecycle settings](docs/design/console.md) · [Protected files and service access](docs/design/protected-inputs.md)

## Review a Draft before it leaves Bay

```sh
bay checkpoint create --name before-refactor  # Save a recovery point before editing
bay apply --dry-run                           # Preview Draft → original without writing
bay resolve --direction apply --path src/parser.rs
bay apply                                     # Review and confirm the outgoing changes
```

![Apply preview: the host changed a timeout and Atlas improved the error. Resolve stages a merge that keeps both edits. Nothing is written until confirmation.](docs/media/review.svg)

**Resolve** stages a decision when both copies changed. **Apply** writes selected changes to the original. **Absorb** brings changes into the Draft instead: preview with `bay absorb -n`, then review with `bay absorb`. Neither commits nor pushes.

A **checkpoint** lets you recover an earlier version. It doesn’t replace an [independent encrypted backup](docs/reference/transfer.md).

## Change protection without starting over

```sh
bay migrate --barrier microvm --dry-run
```

Need a separate kernel for integration tests? Preview the tool, storage and permission changes. After approval, Bay stops the source, verifies a backup and checks the destination before switching. The workspace keeps its identity, mode and history. Only one copy becomes writable.

## Command reference

Run these examples **on the host**. Pick a task, not the whole block. `atlas` is a registered example ID; `$id` is the UUID in the production design. A unique binding supplies it where supported. Variables such as `$plan`, `$receipt` and `$DIGEST` stand for values returned by the relevant review, not arbitrary strings.

[Open and inspect](#open-and-inspect) · [History](#history-and-recovery) · [Transfers](#transfer-changes) · [Workers](#delegate-and-share) · [Backups](#back-up-or-move) · [Setup and access](#setup-and-access)

### Open and inspect

```sh
bay help                    # Discover the installed commands
bay version                 # Identify the installed build
bay list                    # List registered workspaces without opening them
bay list --git --json       # Script a report of local Git observations
bay --interactive           # Same console as bay -i
bay plan atlas              # Inspect the next open without starting it
bay status atlas            # Is this workspace running now?
bay capacity atlas          # Check storage and resource headroom
bay start atlas             # Start the runtime without launching the agent
bay open --id atlas         # Start if needed, then enter the configured terminal
bay shell atlas             # Open a shell instead of the configured agent
bay exec atlas -- git status --short  # Run one command inside and return
bay stop atlas              # Stop the runtime without deleting its files
bay doctor atlas            # Diagnose inconsistent runtime or disk state
bay repair atlas            # Reconcile an interrupted operation after diagnosis
```

For a **new terminal**, choose one entry while the project is stopped. These are alternatives, not global settings:

```sh
bay entry --preset shell atlas -- /bin/bash -i       # Explicit installed shell
bay entry --preset omp atlas -- --auto-approve       # Start OMP
bay entry --preset pi --resume-id "$SESSION" atlas   # Select a saved Pi chat
bay entry --preset exec atlas -- echo 'hello world'  # Run a custom command
bay entry --preset none atlas                        # Remove agent autostart
```

### History and recovery

**Production workflow.** Beginning protects the initial state. Only a verified Apply that leaves the complete host and Draft equal moves that protection. Graceful Stop saves work; it never implies Apply. An abrupt exit cannot guarantee a new checkpoint.

```sh
bay checkpoint create --name before-rewrite      # Workspace files
bay checkpoint create --scope host --name original   # Host files instead
bay checkpoint create --scope paired --include-session --name handoff
bay checkpoint list                              # IDs, trigger, scope and pins
bay checkpoint diff cp-018 current --path src/   # Inspect differences first
bay checkpoint pin cp-018                        # Keep outside rolling retention
bay checkpoint unpin cp-018 --dry-run            # Check whether it would expire
bay checkpoint unpin cp-018                      # Return it to normal retention
```

A paired save captures both sides. Session inclusion adds supported conversation data, not running process memory. To recover, choose **one** destination and inspect the preview:

```sh
bay checkpoint restore cp-018 --to /recovery/atlas-review -n  # Inspect a copy
bay checkpoint restore cp-018 --path src/parser.rs -n         # Restore one file
bay checkpoint restore --apply "$plan"                       # Execute that reviewed plan
```

**Reclaim space:** `bay checkpoint reset --dry-run` lists what would be lost. `bay checkpoint reset` guides you through the required safety checks; `bay checkpoint reset --confirm "$plan"` accepts a specific reviewed reset. This starts new history, not a routine cleanup. [Retention and reset safeguards](docs/design/checkpoints.md)

**Current CLI:** `bay checkpoint --id atlas` creates a verified Git bundle of the running checkout. Add `--if-changed` to skip duplicate saves. This is not the production timeline, a disk backup or a chat export.

### Transfer changes

**Production workflow.** `-n` is short for `--dry-run`: preview and exit. Without it, interactive Apply and Absorb review changes and ask first. A plan authorizes nothing until you confirm it.

```sh
bay apply --from cp-018 --path src/ -n        # Saved Draft → original
bay apply --confirm "$plan"                   # Execute the reviewed Apply
bay absorb --path src/parser.rs -n            # Original → Draft
bay resolve --direction absorb --path src/parser.rs  # Stage a conflict decision
bay absorb --path src/parser.rs               # Review again and import
bay absorb --profile rust-daily -n            # Inspect a followed profile update
bay absorb --file editor --followers -n       # Preview one tracked file across followers
bay absorb --confirm "$plan"                  # Accept the reviewed Absorb
bay apply --undo "$receipt" -n                # Preview reversing a prior Apply
bay absorb --undo "$receipt" -n               # Preview reversing a prior Absorb
```

Undo checks for newer edits. It doesn’t blindly overwrite either side. After resolving a conflict, review a fresh plan.

```sh
bay rename --id "$id" --name "Atlas parser"    # Same UUID, history and bindings
bay fork                                      # Independent workspace with a new ID
bay migrate --barrier microvm -n              # Preview a new barrier for this ID
bay migrate --apply "$reviewed_plan"          # Switch only after verification
```

### Delegate and share

Give a temporary worker one file. Review its result by digest before accepting it back into the parent.

```sh
bay worker create --parent atlas --id review-a --ttl 2h --include src/parser.rs
bay worker result --id review-a                    # Get the proposed change digest
bay worker review --id review-a --digest "$DIGEST" # Inspect those exact bytes
bay worker apply --id review-a --digest "$DIGEST"  # Accept the reviewed change
bay worker discard --id review-a                   # Retire the disposable worker
bay worker gc                                      # Collect expired workers
```

**Two independent Bays?** In the production console, use `bay -i` → **Atlas → Changes → Send to Review**. The recipient inspects the patch in **Inbox** before accepting it into a Draft. Both sides must permit the exchange. A return result needs its own authorization. [Peer channel configuration](docs/design/peer-channels.md) · [How DefraDB tracks delivery](https://raw.githack.com/shahzadlone/notes/main/notes/bay/index.html#defradb)

### Back up or move

`bay recipe atlas` describes how to recreate a project, not its unfinished work. For a recoverable copy, stop the project and use a fresh private key path and a separate archive destination.

```sh
bay keygen "$KEY"                                # Keep this key apart from the archive
bay export --key "$KEY" --out "$FILE" atlas       # Encrypted project archive
bay verify --key "$KEY" "$FILE"                   # Verify before relying on it
bay import --key "$KEY" --fork atlas-copy "$FILE" # Restore as an independent offline copy
```

For a stopped library: `bay export --all --key "$KEY" --out "$FILE"`, then `bay import --key "$KEY" --fork-prefix restored- "$FILE"` on the recipient.

**Transfer ownership instead of cloning:** run `bay owner` on the destination. On the source, `bay move --to "$DEST_OWNER" --key "$KEY" --out "$FILE" atlas` relinquishes the source writer. Transfer the archive and key separately, then `bay import --key "$KEY" "$FILE"` on the destination. [Move and recovery procedure](docs/reference/transfer.md)

**Permanent removal:** `bay destroy --confirm atlas atlas` deletes the stopped project. Verify a separate backup first. Use `bay stop atlas` if you only want to free memory.

### Setup and access

<details>
<summary>Register a Linux microVM using the current CLI</summary>

After [building the CLI and image](docs/getting-started.md#first-project-on-this-laptop), start in the Bay source directory:

```sh
bay init                                      # Create the host registry, not a workspace
image=$(bay image add .build/bay-clean.tar)   # Register a trusted guest image
bay enroll --image "$image" --network off --entry shell atlas
mkdir -p "$HOME/bay-shortcuts/atlas"
cd "$HOME/bay-shortcuts/atlas"
bay bind atlas "$PWD"                         # Register this folder as a shortcut
bay                                         # Enter the guest checkout
```

This enrolls an empty private checkout. To seed it, add `--repo` with a reviewed Git bundle or HTTPS repository at enrollment. Binding a folder does not mount or copy it.

</details>

<details>
<summary>Review and reuse a profile or dotfile</summary>

```sh
bay profile diff --channel stable profile.json   # Inspect a curated profile
bay profile diff-file --channel stable --mode managed --to .vimrc /curated/vimrc
bay profile publish --channel stable --approve-scope "$DIGEST"
bay profile resolve @stable                      # Verify the published revision
bay profile-set atlas @stable                    # Follow accepted revisions
bay profile-set atlas "$DIGEST"                  # Alternatively pin a specific one
bay profile-refresh atlas                        # Queue refresh for a cold open if live
```

Choose one of the two diffs and approve only its reviewed digest. Don’t publish a home directory or credential store. [Profile formats and refresh rules](docs/reference/profiles.md)

</details>

<details>
<summary>Sign a profile release and verify it on another host</summary>

Use a dedicated signing key, **not** the backup key. On the publisher:

```sh
PUB=$(bay profile keygen --out "$SIGNING_KEY")
bay profile trust --channel team --public-key "$PUB" --min-seq 1
bay profile diff --channel team profile.json
bay profile sign --channel team --key-file "$SIGNING_KEY" --approve-scope "$DIGEST"
bay profile export-release --channel team --out "$OUT"
```

On the recipient, authenticate the public key independently, then inspect the transferred release before accepting it:

```sh
bay profile trust --channel team --public-key "$PUB" --min-seq 1
bay profile inspect-release --channel team "$FILE"
bay profile import-release --channel team --expect "$DIGEST" --approve-scope "$FILE"
bay profile-set atlas @team
```

</details>

<details>
<summary>Permit one service without copying the host’s credentials</summary>

```sh
bay set-network atlas balanced   # Approved routes only; off blocks egress, open permits public traffic
bay policy grant-model --url http://127.0.0.1:8080/v1/chat/completions \
  --model local-qwen --ttl 15m atlas local
bay policy list atlas            # Inspect active grants and expiry
bay policy revoke atlas local    # Withdraw this route only
```

For a fetch-only grant, supply the credential through standard input from a trusted host-side provider, not in the command or project config:

```sh
bay policy grant-git --url https://git.example.org/team/atlas.git \
  --operation fetch --ttl 10m --header Authorization --credential-stdin atlas origin
```

[Network controls and broker requirements](docs/reference/network.md)

</details>

[Try the barrier switcher](https://raw.githack.com/shahzadlone/notes/main/notes/bay/index.html#switcher) · [Interactive command examples with output](https://raw.githack.com/shahzadlone/notes/main/notes/bay/index.html#commands) · [Trust boundaries](docs/operator-boundaries.md) · [Implementation plan](PLAN.md)
