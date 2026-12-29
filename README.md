# Bay

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/project-berths.svg">
  <img src="docs/media/project-berths.gif" alt="Give your agent a project, not your home directory. A lighthouse guides a boat between isolated workspaces.">
</picture>

**Start in a folder. Come back to a workspace.** Run `bay` in your project and open a shell or your favorite coding agent. Leave a build running, return from another terminal, then review exactly what changed before it touches your original files.

A **Bay** keeps the checkout, tools, private home and saved conversations together. The project keeps its identity even when you change how it runs. No cloud account or separate session picker required.

[Try the Linux console](#try-the-linux-console) · [First open](#open-your-first-project) · [Configuration](#configure-a-bay) · [Commands](#command-reference) · [Documentation](docs/README.md)

**Before using a real project:** check [daily agent readiness](docs/acceptance.md#daily-agent-readiness) and [operator boundaries](docs/operator-boundaries.md). A private Draft cannot protect your home from other unrestricted agents running as you. Keep an independent backup.

> **Which commands can I run?** The [Rust preview](docs/reference/rust.md) supports Linux Drafts, explicit offline Live editing, recovery and scoped routes. Compare five barriers for a stopped Draft with `bay migrate check`. The [Go release](docs/getting-started.md) uses private microVM checkouts. The screens below illustrate the product design, not a compatibility guarantee.

**Two projects, one workspace model.** This repository builds a [Rust host and guest](docs/design/practical-architecture.md) without Go or Vive. Keep preview data separate from the Go release. [bay.vive](https://github.com/vive-code-lang/bay.vive) is an independent implementation with its own [library roadmap](https://github.com/vive-code-lang/bay.vive/blob/main/LIBRARIES.md).

## Try the Linux console

**For a local shell or OMP, start with the [Rust Process preview](docs/reference/rust.md#first-open--draft-mode--copy-workspace).** Build from source, no guest image or Go needed. For the separate **[Go microVM setup](docs/getting-started.md#first-project-on-this-laptop)** follow its own installation instructions. Both programs are called `bay`. Check `command -v bay` and `bay --version` before using an installed copy. Never share their registries.

<details>
<summary>Check Linux prerequisites and try the Rust picker without installing anything</summary>

From this checkout, use an unprivileged x86-64 Linux account with user namespaces, Bubblewrap 0.13.1, libseccomp development files, pkg-config and delegated cgroup v2. Compare `rustc --version` here with [the toolchain pin](rust-toolchain.toml). If a managed Cargo wrapper supplies its own compiler, inspect its toolchain selection instead; the Cargo version alone is not enough. These checks identify dependencies; they don't qualify isolation.

```bash
(
  set -e
  command -v cargo
  if command -v rustc >/dev/null; then rustc --version; fi
  /usr/bin/bwrap --version
  pkg-config --modversion libseccomp
  test -f /sys/fs/cgroup/cgroup.controllers
  cargo build --locked -p bay-cli --bin bay
  cli="$PWD/target/debug/bay"
  "$cli" --version
  lab=$(mktemp -d)
  export BAY_HOME="$lab/state"
  "$cli" init
  mkdir "$lab/example"
  cd "$lab/example"
  printf 'original\n' > hello
  "$cli" -i
)
```

Press **n** to review this disposable folder, or **q** to quit. The temporary registry stays in the lab; no PATH changes. If your systemd session lacks delegation, start `systemd-run --user --scope -p Delegate=yes bash` and repeat from the checkout inside that shell. If enforcement is unavailable, stop rather than running the agent unconfined.

</details>

## Two choices define a workspace

**Barrier — what can the agent reach?** Choose the lightest option that meets your requirements. Bay never silently switches to a weaker one.

| Barrier | Choose it for | Tradeoff |
| --- | --- | --- |
| **Process sandbox** | Everyday edits with local tools and on-demand RAM and disk | Shares the host kernel |
| **Rootless container** | A repeatable toolchain per project | Shares the kernel; writable mounts expose real files |
| **Sandboxed container** | Extra checks between programs and the host kernel | Some debuggers and builds need compatibility testing |
| [**MicroVM**](docs/reference/rust.md#move-a-draft-into-a-microvm) | A private Linux kernel and project disk, with a separate shell available | Offline guest with fixed RAM and disk |
| [**Full VM**](docs/reference/rust.md#full-vm--q35-on-linux) | Test the paired Linux system under QEMU/KVM | Experimental, offline, one shell, no automatic agent or arbitrary OS image |

**Mode — which files change?** Even a separate kernel can’t protect files you let the agent overwrite.

- **Live Mode — Original Workspace:** edit the same files as your host editor. Changes and mistakes are immediate.
- **Draft Mode — Copy Workspace:** work in a persistent copy. Review changes before they reach the original.

<details>
<summary>Switch modes without starting over · Rust preview</summary>

Stop the Process Bay and all outside writers first. From the bound folder, preview an independent copy with separately reviewed Apply and Absorb:

```sh
bay mode draft --quiesced --allow-exchange --key "$KEY" --out "$BACKUP" -n
```

Repeat with `--confirm PLAN_ID` instead of `-n`. The switch verifies a cold backup and keeps the same UUID, history and private home. The next open writes the copy. To go back, reconcile first and preview `bay mode live` with a **new** backup path. Bay requires a matching tree including Git metadata and a separate `--approve-live` decision before granting direct writes. [Full walkthrough](docs/reference/rust.md#switch-where-edits-land)

</details>

**Task boundary — what can one tool do?** The [Rust task preview](docs/reference/rust.md#run-a-data-only-task) passes explicit bytes to a pinned WebAssembly worker. In the [broader design](docs/design/portable-workspaces.md#bounded-tasks), an analyzer could receive only two approved files and return a typed result. It does not replace the Linux environment running OMP or inherit the agent's account.

**Trial — what if I only want to try an idea?** Start from selected files in a checkpoint, with a fresh home and no network by default. Review a result before bringing it back, keep the experiment as its own Draft, or discard it. Your original workspace stays put.

<details>
<summary>Try a separate Gents session with a local model (Rust preview)</summary>

From a bound, stopped Process Draft with a staged Gents binary, an approved local model route named `local`, and a `src` directory in the latest checkpoint:

```sh
bay trial create --path src --tool gents --model local -n
# Review the exact files, executable and model route. Use the printed plan_id.
attempt=$(bay trial create --path src --tool gents --model local --confirm "$plan_id")
bay trial inspect "$attempt"
bay trial exec "$attempt" -- ls src
bay trial discard "$attempt" -n
```

The tool and model are separate choices. Omit `--model local` to stay offline. Nothing copies your parent login or starts an agent automatically. [Initialize Gents with a local server](docs/reference/rust.md#give-one-trial-a-local-model) · [Review, import, promote or discard](docs/reference/rust.md#try-changes-without-sharing-a-home)

</details>

## Open your first project

Run **`bay` on the host** from your project folder in the [trusted operator's terminal or Herdr session](docs/operator-boundaries.md#before-opening-a-rust-bay-from-herdr). Keep unrestricted agents under a different low-authority login, not just a different tab. If the folder already has a binding, Bay opens that workspace instead of making another copy.

**Keyboard picker · [console design](docs/design/console.md).** In builds with the three-step picker, press **n** in `bay -i` for this folder. Keep the suggested name with **Enter** or type a name starting with a lowercase letter. Move with **↑/↓** to compare a private Draft, a Draft with reviewed exchange, and Live. **Live edits the original immediately.** Selecting a row only takes you to review.

Use **f** to inspect included files and **v** for settings. **Space** advances long reviews. **Esc** returns from an inspection or cancels the wizard. Stop external writers and check for secrets in ignored files before approving with **Y**. The console creates the workspace **stopped**; bare `bay` follows the narrower Draft flow and opens it.

**Seeing `Choose copy, exchange or live` instead?** That's a typed prompt. Enter the word shown or submit a blank line to cancel. Older builds use this flow; on picker builds you can request it with `BAY_PLAIN=1 bay`. [Rust preview controls and limits](docs/reference/rust.md)

**Product walkthrough** · the full setup design, not a transcript of the preview:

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

<details>
<summary>What happens on the second open, from a subfolder or after a crash?</summary>

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/launch.svg">
  <img src="docs/media/launch.gif" alt="A folder binding selects Atlas and resumes an existing OMP terminal.">
</picture>

Review the inventory **before copying**. A Draft can include local edits, untracked files and even ignored files. `.gitignore` does not keep secrets out. Choose **Link existing** instead if you already have a Bay.

A **binding** connects a folder to a stable workspace ID. Run `bay` again from that folder or a subdirectory. Bay finds the nearest binding, not a script in the repo. With several matches, select one or use `bay open --id "$id"`.

| When you type `bay`… | What happens |
| --- | --- |
| OMP is still running in a detached shell | Rejoin that terminal, including the foreground program. No second OMP process. |
| Another terminal has the keyboard | **Watch**, **Request control**, **Open separate shell** or **Cancel**. Highlight a choice to see what access it gives you. |
| The Bay is stopped | Reopen the saved workspace, then start the configured entry. A Draft is not recopied or applied. |
| The barrier or required shell is unavailable | Stop with an explanation. Never launch an unconfined host shell. |

**Shell is the default.** It comes from inside the selected environment, not the host’s `$SHELL`. Ctrl-C goes to the foreground program. Quit a manually launched agent to return to the shell. After a cold start, run OMP yourself again or configure an agent entry below.

**Directory and identity.** If no binding exists, Bay offers setup; it does not trust a repository’s proposed configuration. A broken binding is a repair case, not permission to create a replacement. A name can change; the UUID is what links files, history and policy. An owner mismatch or interrupted write blocks a writable open until reconciled.

**After an interruption.** A dropped client is not a stopped workspace. If the terminal is gone, reopen from the last durable files and verified history. Unsaved buffers, RAM and in-flight tool calls are not restored. Don’t rerun an uncertain operation until you’ve checked its receipt. [Open and resume contract](docs/design/workspace-contract.md#bare-bay-opens-the-configured-workspace)

</details>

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

<details>
<summary>Read the dashboard, join a busy terminal or leave a job running</summary>

| Display | What it tells you |
| --- | --- |
| `GitHub · 2 dirty · 1 ahead` | A GitHub remote is configured. Two paths changed and the current branch has one commit beyond its tracking ref. Not proof of where a push will go. |
| `clean · behind 2` | No local file edits. The local tracking ref contains two commits missing here. Ahead **and** behind means diverged. |
| `no upstream` / detached HEAD / no commits | Push status cannot be inferred. These are not “synced.” |
| `last:` / `unknown` / `Not Git` | Last observation without waking a stopped Bay, no safe observation, or no repo at the workspace root. None implies clean. |

`/` filters the list, **Tab** inspects details, **Enter** acts on the selected item, and **q** leaves the console without stopping jobs. If several terminals exist, choose an exact terminal; if it disappears, refresh rather than launching another agent.

- **Watch** sees the shared screen without typing. **Request control** asks for the existing keyboard, not another session. A denied request leaves the controller in place.
- **Rejoin only**: copy `primary_launch` from `bay terminals`, then run `bay attach --primary LAUNCH_UUID` in the bound folder. If that terminal closed or someone else took control, Bay refuses rather than starting a replacement.
- **Open separate shell** creates an independent terminal in the **same** workspace. Its file writes are real. **Cancel** changes nothing. Unsupported actions explain why on focus.
- A waiting shell, editor or server is not empty. Uncertain activity keeps the Bay running. Set both `on_empty` and `on_detach` to `"keep"` with a zero timer for manual Stop only. `idle_shutdown_minutes = 90` opts into a verified idle timeout, not a countdown from disconnect.

The current guest uses `Ctrl-b` then `d` to detach; the single-controller menu is the production design. [Console rules](docs/design/console.md) · [Git fields](docs/getting-started.md#which-workspaces-need-a-commit-or-push)

</details>

## Configure a Bay

Bay keeps configuration **on the host, outside the checkout**. These are production-format examples, not files the current microVM CLI reads. For the current release use [entry presets](docs/getting-started.md#choose-what-starts) and [profiles](docs/reference/profiles.md).

<details>
<summary>Open defaults.toml and bay.toml · shell, OMP, network, history and lifecycle</summary>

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

**What if I change the defaults?** New Bays pick them up. Existing ones keep their accepted revision until you review an update. Tables merge by key, lists replace rather than append, and explicit `false` is a real override. Remove an override to inherit again. Replacing `[entry]` also replaces its arguments and resume rules.

**What if a profile is unavailable?** A missing pin, invalid signature, unknown key or conflicting destination blocks activation. Changing a followed channel stages a review; it never injects code into a running terminal. Editing TOML cannot grant permissions, disable a host deny or perform a migration. A stricter host restriction takes effect immediately or the affected run stops.

**What do I back up?** Save the accepted config, lock, pinned artifacts and workspace data. Config alone is a recipe. Rebind local paths and reauthorize access on a different machine; never put credentials in TOML.

</details>

## Review a Draft before it leaves Bay

```sh
bay checkpoint create --name before-refactor  # Save a recovery point before editing
bay apply --dry-run                           # Preview Draft → original without writing
bay resolve --direction apply --path src/parser.rs
bay apply                                     # Review and confirm the outgoing changes
```

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/review.svg">
  <img src="docs/media/review.gif" alt="Draft review: compare host and Draft changes, stage a merge, then confirm a transfer that keeps both edits.">
</picture>

**Resolve** stages a decision when both copies changed. **Apply** writes selected changes to the original. **Absorb** brings changes into the Draft instead: preview with `bay absorb -n`, then review with `bay absorb`. Neither commits nor pushes.

A **checkpoint** lets you recover an earlier version. It doesn’t replace an [independent encrypted backup](docs/reference/transfer.md).

## Change protection without starting over

```sh
bay migrate check --id atlas       # Compare targets without a backup key or image
bay migrate --id atlas --barrier microvm --image "$image" \
  --key "$key" --out "$backup" -n  # Review one specific switch
```

**Stop the Draft first.** Compare what each barrier would change, then choose a [registered image](docs/reference/rust.md#move-a-draft-into-a-microvm), a recovery key and a new private backup path. Review the space needed, startup files, checkpoint expiry and permissions you would lose. Repeat the same command with `--confirm "$plan"` instead of `-n`, adding `--approve-startup "$review"` only if requested and after inspecting those files.

Bay verifies the backup and tests the guest before switching. The Draft keeps its UUID and retained history, not running processes or service grants. Only the project and private home come back from the guest on Stop. After returning to a host Draft, review host exchange separately before Apply. [Migration contract](docs/design/portable-workspaces.md)


<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/migration.svg">
  <img src="docs/media/migration.gif" alt="Atlas prepares a verified backup, checks the microVM without grants, then switches the writer while retaining its ID.">
</picture>

## Command reference

Run these examples **on the host**. Pick a task, not the whole block. `atlas` is a registered example ID; `$id` is the UUID in the production design. A unique binding supplies it where supported. Variables such as `$plan`, `$receipt` and `$DIGEST` stand for values returned by the relevant review, not arbitrary strings.

[Open and inspect](#open-and-inspect) · [History](#history-and-recovery) · [Transfers](#transfer-changes) · [Workers](#delegate-and-share) · [Backups](#back-up-or-move) · [Setup and access](#setup-and-access)

### Open and inspect

<details>
<summary>Rust preview · inspect, enter, detach and stop a Process Draft</summary>

```sh
bay help                    # Discover the installed commands
bay version                 # Identify the installed build
bay list                    # List registered workspaces without opening them
bay list --git --json       # Script a report of local Git observations
bay list --git-review       # Show changes, tracking gaps and uncertain Git status
bay --interactive           # Same console as bay -i
bay plan atlas              # Inspect the next open without starting it
bay status atlas            # Is this workspace running now?
bay terminals --id atlas    # Inspect host-managed terminal occupancy
bay start atlas             # Start the runtime without launching the agent
bay open --id atlas         # Start if needed, then enter the configured terminal
bay shell atlas             # Open a shell instead of the configured agent
bay exec atlas -- git status --short  # Run one command inside and return
bay stop atlas              # Stop the runtime without deleting its files
bay checkpoint list --id atlas  # Check which saves remain
```

| Situation | Safe next step |
| --- | --- |
| Need a noninteractive inventory | `bay list --json` for registry data; `bay list --git --json` adds checkout observations. Check `git_report.source` on native rows. Only `tracking: "tracked"` supports ahead/behind. `--git-review` keeps uncertain and cached results. No fetch. |
| Checking launch decisions | `plan` explains the next open without reserving resources. `status` describes the workspace now. On a managed OMP or Pi entry, `bay plan --conversation --id atlas` checks selection privately. Warm selection is not a prediction of cold resume. |
| Need a terminal instead of the agent | `start` prepares the runtime. `shell` asks for a separate terminal. `exec` passes the arguments after `--` to one program inside; quote arguments so the host shell does not expand them first. |
| Stopping with work in progress | Request Stop from the host; review affected jobs and save buffers. Stop isn’t Apply, a push or a reset. In the production design a failed required save must be surfaced, not reported as a protected shutdown. |
| The registry disagrees with the runtime | Follow the recovery instructions in `bay status atlas`. Don’t delete disks, adopt an unknown runtime or restart a moved writer. If identity or recovery can’t be proven, keep the workspace closed. |

[Runtime limits and checks](docs/reference/runtime.md) · [Host trust boundary](docs/operator-boundaries.md)

</details>

<details>
<summary>Rust preview · choose a shell or an approved preset for one Open</summary>

For **Process, Container and gVisor**:

```sh
bay entry list --id atlas          # Approved names, not command arguments
bay entry list --check --id atlas  # Stopped: directories, tools, records and replay
bay --entry shell --id atlas       # Primary interactive shell
bay --entry none --id atlas        # Start without attaching
bay --entry default --id atlas     # Use the configured entry
```

Substitute an approved name for `shell` to use a preset once. This does not change the default, reset a consumed command or replace an attached agent. Use ordinary `bay` to rejoin. To keep the primary running and work alongside it, use `bay shell atlas`.

**On VMs**, named entries stay inactive and `entry list --check` is unavailable. On a microVM Draft, `--entry shell` opens a separate shell. Full VM has only one terminal: detach with F6 and use `bay open atlas` to rejoin, not `bay shell`. [Rust entry controls](docs/reference/rust.md)

</details>

<details>
<summary>Go release · change the VM’s configured entry</summary>

For a **new terminal**, choose one entry while the project is stopped. These are alternatives, not global settings:

```sh
bay entry --preset shell atlas -- /bin/bash -i       # Explicit installed shell
bay entry --preset omp atlas -- --auto-approve       # Start OMP
bay entry --preset pi --resume-id "$SESSION" atlas   # Select a saved Pi chat
bay entry --preset exec atlas -- echo 'hello world'  # Run a custom command
bay entry --preset none atlas                        # Remove agent autostart
```

Changing entry does not install a tool. A command must exist inside the barrier. OMP and Pi store separate conversation IDs and working directories. A missing exact session is an error, never a silent switch to the newest chat. Claude and Codex can run as commands without an exact-resume guarantee. A normal exit can open a shell if requested; a failed launch cannot. Host subscriptions, credentials and sessions are **not** inherited. [Agent setup and conversation import](docs/getting-started.md#choose-what-starts)

</details>

### History and recovery

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/history.svg">
  <img src="docs/media/history.gif" alt="Beginning stays protected until a verified matching Apply. The previous protected point rolls into history.">
</picture>

<details>
<summary>checkpoint create · list · diff · pin · unpin · restore</summary>

**Production workflow.** Beginning protects the initial state. Only a verified Apply that leaves the complete host and Draft equal moves that protection. Graceful Stop saves work; it never implies Apply. An abrupt exit cannot guarantee a new checkpoint.

```sh
bay checkpoint create --name before-rewrite      # Workspace files
bay checkpoint create --scope host --name original   # Host files instead
bay checkpoint create --scope paired --quiesced --include-session --key "$key" --name handoff -n
bay checkpoint list                              # IDs, trigger, scope and pins
bay checkpoint diff cp-018 current --path src/   # Inspect differences first
bay checkpoint pin cp-018                        # Keep outside rolling retention
bay checkpoint unpin cp-018 --dry-run            # Check whether it would expire
bay checkpoint unpin cp-018                      # Return it to normal retention
```

A paired save captures both sides. In the [Rust preview](docs/reference/rust.md#encrypted-conversation-checkpoints), `bay checkpoint` and normal Stop automatically include the selected, saved host-managed OMP or Pi conversation. **+ encrypted session** means it was saved. A warning means the files were saved without the requested conversation. Save the recovery key separately with `bay checkpoint key --out /private/session.key -n`, then confirm the reviewed plan.

In `bay -i` → History → **r**, **Workspace only** is selected first. Hover or move with `j`/`k` to compare Everything, Conversation only and Open as a new Bay. Click or press Enter to preview, not confirm. `bay restore POINT --session-only -n` previews a fresh conversation without switching away from the current one. Plain `bay restore POINT` still restores files only.

To recover files, choose **one** destination and inspect the preview:

```sh
bay checkpoint restore cp-018 --to /recovery/atlas-review -n  # Inspect a copy
bay checkpoint restore cp-018 --path src/parser.rs -n         # Restore one file
bay checkpoint restore --apply "$plan"                       # Execute that reviewed plan
```

| Frequency | Additional automatic saves |
| --- | --- |
| `manual` | None after Beginning. Explicit saves still work. |
| `minimal` (default) | Before graceful Stop, including verified empty and idle shutdown. No save just for disconnecting. |
| `balanced` | Also before Restore, project Absorb, peer acceptance, Apply, migration or a mode change. |
| `frequent` | Also before writable opens, reattachments and approved control handoffs. |

**Coverage.** Host needs separate read permission and has no conversation. Paired means both snapshots from one consistent operation. Disable automatic conversation capture with `include_session = false` in `[checkpoints]`. Bay does not intentionally include account stores, but a secret pasted into chat can survive in history. A failed Beginning blocks launch.

**Compare before restoring.** `bay checkpoint diff origin cp-018` compares Beginning to a concrete ID. `current` is a stable view, not the last save. An expired ID stays expired. Browse without booting. Restore to a **new** private folder for inspection. An exact in-place restore can remove later additions in the selected scope only. File restore leaves the Git index alone; Git administrative state needs a separate review.

**Protection follows agreement.** A matching single file isn’t enough. Verify both complete trees, including ignored paths and permissions, and seal the paired save before releasing the old point into rolling history. A mismatch, partial visibility, failed capture, cancellation or no-op leaves protection where it was. A pinned former protected point stays pinned. [Scope and protected point](docs/design/checkpoints.md#last-matched-apply)

</details>

<details>
<summary>checkpoint reset · retention, space warnings and irreversible cleanup</summary>

**Reclaim space:** `bay checkpoint reset --dry-run` lists what would be lost. `bay checkpoint reset` guides you through the required safety checks; `bay checkpoint reset --confirm "$plan"` accepts a specific reviewed reset. This starts new history, not a routine cleanup. [Retention and reset safeguards](docs/design/checkpoints.md)

- `retain = 3` means three rolling saves **plus** one protected point and any pins. `"all"` removes the count limit. A lower limit shows affected IDs before approval. Pins are independent of protection; unpinning can make an old point immediately eligible for expiry.
- Low space warns and keeps history local. At the hard reserve the save fails. Shared chunks mean expiring a point may free zero bytes. Undo records and cold backups are separate; an operation that cannot reserve rollback space refuses to write.
- Reset requires unpinning first. Keep the Draft private by default, or review Apply separately. Cleanly stop, exclude writers, verify current files and create a **new Beginning** before discarding old history. No clean Git branch, remote or matching host copy is required for a private Draft.
- Confirm the final stopped-state plan, not an earlier estimate. Success leaves the same Bay stopped with one point and a new history ID. A normal future trigger may add another. Cancel before confirmation to retain the history.

</details>

<details>
<summary>Current Git checkpoint · local bundle, recurring saves and optional publication</summary>

**Current CLI:** `bay checkpoint --id atlas` creates a verified Git bundle of the running checkout. Add `--if-changed` to skip duplicate saves. This is not the production timeline, a disk backup or a chat export.

```sh
bay checkpoint --id atlas --status        # Inspect the last tick, even while stopped
bay checkpoint --id atlas --if-changed    # One tick; never starts a stopped guest
bay checkpoint --id atlas --push-url https://git.example.org/team/atlas.git \
  --approve-ref refs/heads/bay-wip/atlas/review
```

The bundle represents tracked working files and nonignored untracked files, not staged-only bytes, ignored data or the private home. It doesn’t advance the working branch. Explicit one-off publication needs a reviewed new ref. Strict-off keeps the verified bundle but denies that publication. A recurring tick uses `--approve-prefix` instead; offline ticks save locally, not to an upload queue. Reconnecting does not publish an unchanged local save. No timer is installed by default. [Publication limits and timer recipe](docs/reference/workflows.md#optional-recurring-checkpoints)

</details>

### Transfer changes

<details>
<summary>apply · absorb · resolve · conflict choices, approvals and undo</summary>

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

**Permissions are directional.** Apply is a one-time write from a Draft or a saved point, not a two-way sync. Live already edits the original. The sample Atlas config permits Apply to two paths; it does **not** permit reading future changes. For project Absorb, explicitly approve these additional keys **inside** `[workspace]`:

```toml
absorb_source = "/projects/atlas"
absorb_paths = ["src/", "tests/"]
```

A tracked file or profile is a separate input. `bay absorb --file editor -n` reviews a single Bay; `--followers` reviews the explicit eligible group, not all workspaces. The normal approval unit remains one Bay.

**Bay compares contents and metadata against the last agreement**, not whichever timestamp is newer. Swap source and destination for Absorb.

| Difference | Preview |
| --- | --- |
| Equal versions | No write. |
| Only destination changed | Keep its edit and report the divergence. |
| Only source changed | Offer the incoming edit. A deletion needs its own approval. |
| No agreed base, competing additions, edit/delete, type mismatch or both changed | Require explicit resolution. No automatic binary merge. |

Bare `bay resolve` asks for the direction. **Keep destination** skips the path. **Use source** replaces only the destination. **Keep both** needs permission for a fresh sibling filename. **Merge** stages reviewed text against a known base. **Decide later** blocks the selected transfer. No choice writes the destination until the separate confirmation.

**A stale preview is not reusable.** A changed path, owner, policy, source, target or elapsed approval window requires a fresh plan. A narrower selection also gets a new preview. Bay reserves recovery space, rejects unsafe links and path collisions, records destination preimages and verifies the result. Interruption blocks new writes until recovery; a third, unexpected version is a conflict. [Shared write and recovery protocol](docs/design/checkpoints.md#shared-restore-and-apply-transaction)

</details>

<details>
<summary>rename · fork · migrate · keep identity or make a new workspace?</summary>

```sh
bay rename atlas-parser --id "$id" -n         # Review a new label
bay fork recovered --key "$key" --sha256 "$backup_sha256" "$archive" -n
bay migrate check --id "$id"                  # Compare barriers, not a cutover
bay migrate receipts --id "$id" --redacted    # Inspect committed transitions
```

**Rename** updates the label, not the storage key or peer identity. **Fork** restores a pinned archive under a new name and independent identity without the original’s grants or trusted relationships. These two examples only preview; replace `-n` with `--confirm "$plan"` from that exact review to proceed. **[Migrate](#change-protection-without-starting-over)** preserves the ID and has one writer.

Before migration, review missing tools, unsupported metadata, disk headroom, private home, conversation compatibility, cache exclusions and any protection you would lose. An incompatible Live mount is not permission to convert to Draft. An unconfined launch needs a separate warning. A verified cold backup is mandatory even with manual checkpoints.

Stage without grants; verify files, remapped working directory and supported conversation IDs. No running RAM, process or active account grant transfers. A failed destination check leaves the source recoverable. If the writer handoff is uncertain, inspect ownership before retrying; never bring both online. [Conversion contract](docs/design/workspace-contract.md#proposed-conversion-workflow)

</details>

### Delegate and share

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/delivery.svg">
  <img src="docs/media/delivery.gif" alt="Atlas offers a reviewed patch. Review stages the patch before accepting it into a private Draft.">
</picture>

<details>
<summary>worker create · result · review · apply · discard · gc</summary>

A temporary worker gets the **entire committed HEAD tree** plus the one unfinished file selected here. Check the committed tree and image for sensitive material before delegating.

```sh
bay worker create --parent atlas --id review-a --ttl 2h --include src/parser.rs
bay worker result --id review-a                    # Seal the patch, retire the VM and return its digest
bay worker review --id review-a --digest "$DIGEST" # Inspect those exact bytes
bay worker apply --id review-a --digest "$DIGEST"  # Accept the reviewed change
bay worker discard --id review-a                   # Delete the worker and any saved patch
bay worker gc                                      # Collect expired workers
```

- **Create:** fresh ID, private disk and home, offline, no inherited conversations, grants, profile, Git history or nested workers. `--include` takes repeatable exact nonignored relative files, not a directory or glob. It copies working bytes or a deletion, not a staged-only value.
- **Return:** restart a stopped worker before expiry to collect results. After sealing, repeat `result` to retrieve the same digest without applying it. Treat patches as untrusted; escaped output isn’t a semantic review of binary data.
- **Accept:** the digest, parent, base commit and selected work must still match. A conflicting edit blocks acceptance. No automatic commit, host write or replay after an uncertain result. Inspect before retrying.
- **Expire:** two hours by default, at most seven days. Expiry denies new work and results; it isn’t a background deletion timer. Run `gc` to reclaim expired and incomplete workers. `discard` also destroys a returned patch. [Worker disclosure and recovery](docs/reference/workflows.md#sibling-worker)

</details>

<details>
<summary>bay -i → Changes · send a patch to a different Bay</summary>

**Two independent Bays?** In the production console, use `bay -i` → **Atlas → Changes → Send to Review**. The recipient inspects the patch in **Inbox** before accepting it into a Draft. Both sides must permit the exchange. A return result needs its own authorization. [Peer channel configuration](docs/design/peer-channels.md)

A worker is disposable. A peer has its own identity, policy and operator. Each host sets a ceiling of `none`, `in`, `out` or `both`. Omission allows nothing. For example, the sender adds this to its trusted `bay.toml`:

```toml
[peers]
direction = "out"

[[peers.channels]]
peer = "b2222222-2222-4222-8222-222222222222"
channel = "proposal"
direction = "out"
type = "change-set.v1"
paths = ["src/parser.rs"]
max_bytes = 65536
ttl_seconds = 1800
review = "each"
```

The receiver must independently allow that sender, type, path and direction. A matching rule does not bypass review. Accepting into Live writes real host files; accepting into Draft stays private. Revocation blocks future release, not a recall of bytes already disclosed.

| Receipt | What to do |
| --- | --- |
| `pending-local` | The peer is offline. Nothing has been delivered. |
| `attempted-unconfirmed` | Reconcile the receipt before retrying the same approved, unexpired exchange. |
| `staged` | The receiver has custody. This does **not** prove acceptance, a merge or a test pass. |
| `refused` | Check permission and expiry. A changed offer needs fresh approval. |

DefraDB can index approved records and receipts; PINC can connect paired nodes. Neither a replicated document nor a database permission grants access to a workspace. [Pairing and revocation](docs/design/peer-channels.md#exchange-failure-and-revocation)

</details>

### Back up or move

<details>
<summary>Group several Drafts · resume an interrupted backup · recover a deleted Bay</summary>

In the Rust preview, name a selection once and review the exact members by UUID. These operations are separate: saving the group does not create a backup, copying a backup does not move ownership, and quarantine does not free disk space.

```sh
bay group create backend api database -n
bay group create backend api database --confirm PLAN_ID
bay group show backend
bay group backup backend --key "$KEY" --out "$FILE" -n
```

Keep `backup_sha256` from the confirmed backup separately. Choose **import** for inactive files or [fork the group](docs/reference/rust.md#recover-the-entire-group-as-offline-drafts) for independent offline Drafts in a new registry. For mixed barriers, `--defer-images` preserves each pin until you install the matching image. Neither transfers ownership. Use an absolute output path in a private directory.

```sh
bay verify --key "$KEY" --sha256 "$backup_sha256" "$FILE"
bay group fork --key "$KEY" --sha256 "$backup_sha256" --out "$NEW_REGISTRY" "$FILE" -n
bay group fork --key "$KEY" --sha256 "$backup_sha256" --out "$NEW_REGISTRY" "$FILE" --confirm PLAN_ID
BAY_HOME="$NEW_REGISTRY" bay group show backend
```

To copy a large archive in batches, use [`bay transfer`](docs/reference/rust.md#recover-without-handing-over-permissions) and resume with the returned transfer ID.

For a stopped Bay, `bay trash put api -n` previews quarantine. Confirm separately. `bay trash list` shows retained bytes, checkpoints and IDs; `bay trash restore UUID -n` previews recovery. **Purge is permanent** and has its own review. The original host directory is never a purge target.

</details>

<details>
<summary>recipe · keygen · export · verify · import · recover an independent copy</summary>

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/backup.svg">
  <img src="docs/media/backup.gif" alt="Stop, export, verify and restore an independent offline fork.">
</picture>

`bay recipe atlas` describes how to recreate a project, not its unfinished work. For a recoverable copy, stop the project and use a fresh private key path and a separate archive destination.

```sh
bay keygen "$KEY"                                # Keep this key apart from the archive
bay export --key "$KEY" --out "$FILE" atlas       # Encrypted project archive
bay verify --key "$KEY" "$FILE"                   # Verify before relying on it
bay import --key "$KEY" --fork atlas-copy "$FILE" # Restore as an independent offline copy
```

For a stopped library: `bay export --all --key "$KEY" --out "$FILE"`, then `bay import --key "$KEY" --fork-prefix restored- "$FILE"` on the recipient.

Use a new output name, not a symlink or an existing archive. The 32-byte binary key belongs in a private operator-owned file, never a password argument. Losing it loses recovery; anyone holding it can also produce archives. Verify the source independently and rehearse an offline fork.

`--all` excludes workers and retired projects. Shared artifacts travel once. The applied profile and guest disk include private data; arbitrary local caches, administrative settings and Session Map shortcuts are not an infrastructure backup. Disk capacity stays fixed. Rebind folders, reauthorize grants and check any saved conversation before connecting a restored guest. If a library import is interrupted, preserve the original archive and inspection evidence; do not overwrite a conflicting or missing verified disk. [Restore rehearsal](docs/reference/transfer.md#rehearse-losing-the-source-laptop)

</details>

<details>
<summary>owner · move · destroy · single-writer handoff and permanent removal</summary>

**Transfer ownership instead of cloning:** run `bay owner` on the destination. On the source, `bay move --to "$DEST_OWNER" --key "$KEY" --out "$FILE" atlas` relinquishes the source writer. Transfer the archive and key separately, then `bay import --key "$KEY" "$FILE"` on the destination. [Move and recovery procedure](docs/reference/transfer.md)

**Permanent removal:** `bay destroy --confirm atlas atlas` deletes the stopped project. Verify a separate backup first. Use `bay stop atlas` if you only want to free memory.

Confirm the public owner ID from the actual destination registry and an unused target ID. Prior handoffs and tombstones can reserve names. A move can retire the source **before** output publication completes. Never clear its retirement marker, roll back the registry or run the retained disk directly. If the archive is missing after retirement, retry the same project and destination with a new output name. A move preserves identity; a fork does not. [Interrupted handoff](docs/reference/transfer.md#move-one-writer)

</details>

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

`init` prepares only the registry. `image add` needs the actual archive, not a container tag; check `--sha256` against an independently trusted digest. `--repo` fetches on the host even if runtime egress is off. For offline enrollment, supply a reviewed local Git bundle. A missing or invalid image is not a reason to launch the project on the host. [Guest image and tools](docs/reference/guest.md)

</details>

<details>
<summary>Review and reuse a profile or dotfile</summary>

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/profile.svg">
  <img src="docs/media/profile.gif" alt="A profile change stays pending until review and a cold open.">
</picture>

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

- **Managed** files point at a reviewed generation. An occupied target, modified generation or missing expected link is a conflict. Save private changes separately before resolving it. Removing a managed file removes the verified link, not your private directory.
- **Seed** initializes a missing file once. Future edits and deletions are yours; rollback does not recreate the seed. Unmentioned private paths stay private.
- `bay profile-set atlas @stable -- docs parser` names exact IDs. Duplicate or ineligible targets fail preflight. A write failure can leave partial progress; inspect `bay list --json` and retry the same selection. Attaching to a live terminal does not trigger activation. A pinned digest rolls back content, not past program side effects.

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

Verify the channel, public key and minimum acceptable sequence separately. Do not blindly use the example floor of `1` for an established channel. Reject stale, unexpected or incorrectly signed releases. Importing a verified artifact doesn’t activate it for a project or transfer trust in a source registry.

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

`off` blocks data routes including the model broker. `balanced` alone grants nothing. `open` permits public egress without the broker, not a blanket account login or inbound port. The running application must use the approved route. Model grants constrain the model and operation. Git fetch is not push, LFS, a sibling repository or a submodule grant. Expiry or revocation cannot undo prior disclosure. [Configure Pi or OMP](docs/reference/network.md#use-pi-191-without-giving-the-guest-a-credential)

</details>

[Trust boundaries](docs/operator-boundaries.md) · [Design previews and specifications](docs/design/README.md) · [Implementation plan](PLAN.md)
