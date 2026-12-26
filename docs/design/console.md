# Bay Console · `bay -i`

**Go release:** `bay --interactive` or `bay -i` opens the [workspace Git dashboard](../getting-started.md#which-workspaces-need-a-commit-or-push). It reports the actual guest checkout or a labeled last observation; it does not fetch from GitHub or start stopped guests to collect metrics. See the [Rust preview](../reference/rust.md#first-open--draft-mode--copy-workspace) for its terminal and dashboard controls. Every barrier must supply the observation or explicitly report unknown. Never substitute a host binding for a Draft's checkout.

**The broader console below is a design proposal.** One terminal, no project directory, Session Map installation, multiplexer on the host or subscription required. Close the console without closing your work. See [today's commands](../getting-started.md), [workspace identity](workspace-contract.md) and [Live Mode — Original Workspace, Draft Mode — Copy Workspace and Apply](checkpoints.md).

**Migration review:** display source and target machine, provider and mode separately. Show remap versus transfer, bytes to copy versus backup, unavailable tools, changed executable inputs, quarantined files, revoked routes, writer generation and recovery path. For a downgrade, focus Cancel; describe consequences on both hover and keyboard focus. If custody cannot be proven, disable Move and explain why a separately named [fork](portable-workspaces.md#distributed-custody) needs a new ID.

## Interaction design · one workspace, several views

**Direction, not a platform support claim.** Make the original folder and the agent's writable folder impossible to confuse. A first-time operator should answer three questions without looking up a command: *Where am I? What can change? How do I back out?* A returning operator should get directly back to the selected shell or conversation. No splash screen, forced tutorial, dashboard detour or animation delay on `bay`.

### First open

An ordinary line reader prints an Up arrow as `^[[A`. Fix this at the input boundary: one terminal event owner for the whole picker, not a line prompt with escape codes stripped afterwards. Keep the current CLI for explicit, noninteractive use. On a capable terminal, use one stable frame:

| Step | What gets focus | What the operator learns |
|---|---|---|
| 1 · Name | Editable folder-derived suggestion. Enter keeps it; typing replaces it. | Exact source and suggested name are distinct. No need to type `.` or a UUID. Validate collisions again on submission. |
| 2 · Workspace | Private Draft first. Arrow keys move the marker, Enter selects, Esc cancels. | **Draft — Copy Workspace** keeps work private. **Draft with exchange** permits separately reviewed Apply and Absorb. **Live — Original Workspace** edits and deletes host files immediately. These are two modes, not three barriers. Never remember Live as the next default. |
| 3 · Review | Summary, then inspectable file inventory and full policy. | Show real writable location, network, entry, included ignored and Git files, external-writer warning, Beginning and space. A choice is not approval. Keep the explicit confirmation separate; neither key repeat, pasted text nor returning from a submenu should authorize a write. |

`bay -i` **New from folder** creates stopped and returns to the selected row. **Empty Draft** has no host source. Bare `bay` in an unbound folder follows its narrower reviewed Draft path and opens only after creation. Do not offer options the current path cannot honor. Keep optional settings behind an explicit review instead of making every new user configure a barrier, shell, agent and profile. An invalid name should explain the rule and keep the edit. If inputs changed, discard the approval, explain which input changed and offer a new preview. Never carry approval across a resize that hides its consequences.

### Visual language and motion

- **Shape before color.** A small tide mark and Bay wordmark anchor the header. Use a quiet rule, a strong title, a short contextual sentence, then a consistent action strip. Reserve inverse or outlined rows and a leading pointer for the cursor. Use cyan for focus, green for verified success, amber for host writes or attention, red for failure. A stopped workspace is neutral, not an error. Never infer safety from green text.
- **Native terminal first.** Preserve the user's background and font. No patched font, icon pack, theme, mouse, GPU graphics extension or external picker required. Distinguish current, selected, disabled and unavailable using words or shapes in monochrome. Respect nonempty `NO_COLOR`; keep a plain, line-oriented path for screen readers and limited terminals. Disable animated effects in plain mode. Keep structured output free of decorations and progress messages.
- **Spend rows on decisions.** On a short 90×13 pane, reserve rows for the title, selected name, choices, focused consequence and keys. On larger terminals add details rather than inflating the logo. Use a single key strip with at most five primary actions; `?` reveals the rest. Label the actual next action: Open, Attach, Inspect or Review, never a generic Go. A focused Live warning outranks artwork, metrics and help. No horizontal scroll to find a safety warning.
- **Progress, not decoration.** Only show activity once a real operation has lasted 200 ms. Prefer measured bytes, counts and phase names; when totals are unknown, use a small traveling wave at most 8 frames/s, never a guessed percentage. Announce completion after the durable receipt, not on submission. Stop on loss of visibility. Never animate a decision target, flash the whole screen, move selection under the user or clear a warning on a timer. Reduced motion replaces transitions with text and an explicit Refresh action. No animation timer at rest.
- **Find rather than memorize.** Search by name first, then ID or known entry; show matched characters, preserve selection by UUID and use stable tie breaks. The proposed `:` palette has grouped, searchable verbs (Open, Inspect, Changes, History, Access, Settings). Show shortcuts and disabled reasons beside results. Keep review and execution separate. Escape restores the previous filter, selection and scroll. Never execute a fuzzy match from text alone. A pointer can focus and inspect, never silently accept a dangerous choice.

### The same controller on every surface

```mermaid
flowchart LR
    Term[CLI and keyboard console] --> API[Versioned host operations]
    Desk[Desktop workspace view] --> API
    Pane[Multiplexer picker] --> API
    API --> Review[Review and authorization]
    Review --> Run[Workspace and terminal owner]
    Run --> Snap[Redacted observations]
    Snap --> Term
    Snap --> Desk
    Snap --> Pane
```

Target a portable **client**, not identical sandbox support everywhere. Keep state transitions, labels, eligibility, focus, review data and observation age independent of Unix paths, terminal drawing and Linux cgroups. A client asks what the host supports. On Windows or macOS without a qualified local provider, identify the missing capability and offer only supported inspection or a separately authorized connection to a compatible host. Never launch a host shell in place of a barrier. Test Windows Terminal/ConPTY, macOS terminals, Linux terminals, SSH and small nested panes separately before advertising them. No remote service or listener enabled by default.

| Surface | First useful release | Explicit boundary |
|---|---|---|
| Terminal | Three-step enrollment, library, contextual choices, readable review and error recovery. Then command palette, progress and Resources. | Own the terminal only while the console is foreground. Preserve the caller's terminal state. |
| Herdr, Gentrix, tmux and Zellij | A compact status item and searchable picker. Show active Bay, mode, dirty/ahead state and attention. Select to focus a registered pane or open a new pane by stable ID. | Opt-in per integration. Use an argument vector, not shell interpolation. Never scrape panes, feed keystrokes, intercept unrelated shortcuts or equate closing a pane with Stop. Verify the binding before focusing. |
| Desktop | Read-only library and selected-workspace inspector first. Narrow sidebar, status header, changes/history timeline, resource charts and command search. Then reviewed lifecycle operations; open an external terminal before considering a built-in emulator. | Local bundled UI, no remote content, no general shell/filesystem bridge. Use the same controller approvals, not a second registry. Separate trusted review from workload output. Support keyboard, scalable text, system contrast and screen readers. |

### Resources · what is using my machine?

A proposed **Resources** tab answers *what is busy, what is growing and what can I reclaim?* Show the selected workspace and its descendants separately from overall host headroom. Start with a compact current value, unit and age; expand into one minute of samples with a text equivalent. Use a common time cursor. Freeze the view without pausing the workload. Never treat observation as consent to stop, reclaim or raise a limit.

| Signal | Definition and guardrail |
|---|---|
| CPU | Delta of CPU time divided by monotonic wall time; 100% means one logical core. Show scope and any quota. A reset or a new run needs two observations. |
| Memory | Label charged, anonymous and file-cache bytes separately where available; show swap, limit and pressure independently. Don't sum overlapping scopes or imply a large limit is allocated RAM. |
| Storage | Separate project, private home, history, shared tool store, free space and reserve. Label apparent vs allocated size. Reclaimable is unknown until established with sharing accounted for; do not sum reflinked trees as exclusive bytes. |
| I/O and network | Show read/write rates and supported traffic counters. Broker traffic is not total network traffic. No destination, request body, command line, token, transcript or project path in the default stream. |
| Work and recovery | Show active terminals, observed workers, current operation, last successful checkpoint and latest verified backup separately. Unknown work is not idle; detached is not stopped. |

Sample a **visible selected** run at most once per second by default; keep the library's five-second refresh budget. Share one bounded collector per run across clients, with a 60-sample in-memory window and latest-value delivery for slow readers. Use `(workspace UUID, run epoch, source, monotonic sample time)` and explicit `observed / stale / unavailable / stopped` states. End the series on an epoch change. After two missed periods show last-known values with age, never a zero line. Discard late samples from prior runs. Stop detailed sampling when the last viewer leaves. No recursive disk walks, Git fetches or guest startup on a timer. Measure storage on demand or from existing accounting. Keep Linux [cgroup v2](https://docs.kernel.org/admin-guide/cgroup-v2.html) details in the provider. Report unsupported counters honestly on other hosts.

### Implementation choices and references

| Reference | Adopt | Avoid |
|---|---|---|
| [Charm Huh](https://github.com/charmbracelet/huh#accessibility) and [fzf](https://github.com/junegunn/fzf) | Grouped choices, accessible text forms, instant filtering and selection previews | A Go runtime or shell preview command just to pick an option |
| [Lazygit](https://github.com/jesseduffield/lazygit/blob/master/docs/keybindings/Keybindings_en.md) and [bottom](https://github.com/ClementTsang/bottom#features) | Contextual help, separate refresh from network operations, inspect trends at a chosen time scale | Exposing every shortcut or graph at once |
| [Crossterm](https://github.com/crossterm-rs/crossterm/tree/0.28) and [Ratatui](https://ratatui.rs/concepts/backends/) | Keep the existing Rust terminal backend first. Trial Ratatui's buffered layout and test backend when panels warrant it. Check Rust version, binary cost and use exactly one compatible Crossterm event queue. | Two independent raw-mode owners, a framework rewrite before fixing first use |
| [TachyonFX](https://github.com/ratatui/tachyonfx) | Study small transitions for activity only, compare with a simple timed glyph | Mandatory rendering loop or shader dependency |
| [Zellij permissions](https://zellij.dev/documentation/plugin-api-permissions) | Separate state visibility, pane creation and writing input | A status plugin granted terminal contents, environment or input access |
| [Tauri capabilities](https://v2.tauri.app/security/capabilities/) and [Iced](https://github.com/iced-rs/iced) | Prototype the desktop inspector with Tauri's explicit per-window allowlist. Compare native Rust Iced on accessibility, startup, packaging, memory and software rendering before choosing. | A privileged webview, unnecessary network dependency or GUI requirement for `bay` |

## What the operator must be able to verify

The [TestShield ledger](../planning/README.md#testshield-field-review--gates-before-polish) tracks these scenarios. They describe acceptance criteria, not features guaranteed in a build.

**“Am I looking at the same conversation?”** Preserve a coherent terminal frame, not an arbitrary tail of bytes. Synchronize the current screen and subsequent updates at one sequence boundary. Account for the alternate screen, cursor, wraps, Unicode width and partial control sequences. Never replay a prompt as input. A warm attach keeps unsent input; Stop promises saved state, not an unsent editor buffer. If reconstruction is unavailable say so, request a repaint and never suggest resending the turn. On the old build a resize helped distinguish stale display from lost history.

- Run OMP in 100×28 and 101×28. During a long reply and after a command, test Ctrl-] and an interrupted reader. Rejoin at the same size **before** resizing; compare against a continuously drained reference. One question, one input bar, no fragmented glyphs or extra provider requests. Then change width by one and back. Cross-check the same stream with a second terminal renderer, not as a second independent run.
- After `/new` and a second saved turn, show **Last launched** and **Will resume** when different. Distinguish these from the running conversation. A busy status offers a safe inspection path, never a lock filename. A cold open must show the predicted conversation.

**“What will change on my machine?”** In Review, show the workspace, direction and absolute destination first. Pick changed paths with the keyboard; keep explicit path selection for scripts. For each path show create/replace/delete, bytes, permission change, conflict or match against the base. Offer a deliberate local **View diff** before confirmation; compare current destination to proposed output, not merely Draft to its ancestor. Reverse the roles for Absorb. Never pass content to an external diff tool, log it or show it automatically in a shared pane.

```text
Apply 1 file to the original                 atlas · Draft
From   Private copy       To   /projects/atlas
src/marker.txt            Replace · 0600 unchanged
− untouched
+ from-omp
Host matches the reviewed base. No staging or push.
[Review IDs and hashes]   [Esc Cancel]   [Apply to original]
```

This is the expanded synthetic text view. Escape terminal controls in names and contents, bound work and output, mark omissions, binary data and truncation. Sensitive contents stay concealed unless explicitly revealed under policy. A partial view is never labeled complete. Keep full digests and the review ID in details. Bind both TUI and CLI previews to the same immutable plan. Revalidate both sides at execution; changed bytes, modes, identity or conflict invalidate approval. Test cancellation, queued input, concurrent edits, additions, deletions and a permission-only change. Compare approved bytes to actual output, verify the index is untouched and use the resulting receipt to preview Undo.

**“Can I send a prompt?”** Show project, **Live · original** or **Draft · copy**, entry and next action outside the application's input area. Distinguish staged OMP, no model route, eligible next launch, provider unverified, observed success and withdrawn access. Balanced networking alone proves none of these. Offer local setup guidance, host route review or offline editing without prompting for a host login or making a probe. At 94×25 withdraw a synthetic route while typing; show a single host-side explanation, leave the cursor and text intact, deny further use, and distinguish an ordinary connection failure. Never mix relay stderr into the application PTY.

**“Which workspace is selected?”** Use seven rows including `atlas-design-system-review-east` and `atlas-design-system-review-west`, one Live and one non-Git folder. At 120×34, 80×24, 60×12 and 52×10, test navigation, History, next-open review, help, Stop, resize and cancel. Fit by display cells, middle-shorten names without losing distinguishing suffixes, drop optional columns before labels, and keep key/action pairs together. Avoid splitting words in prose. Keep heading, counts, selection, mode and footer visible or switch to explicit read-only mode. Never truncate a safety warning to enable action. Use marker plus contrast, text for Live, readable status and times, with full ID, settings and precise timestamp in details. Verify monochrome, dark and light terminals.

## What belongs where

| Need | Entry point | Authority |
|---|---|---|
| Continue this folder | `bay` | Open the bound Bay; no extra screen on the ordinary path. |
| Go straight to a known Bay | `bay open --id ID` | Same checks and attachment rules, no library navigation. |
| See and operate all my Bays | `bay -i` | Built into Bay. No second registry, launch policy, project tree to maintain or duplicate runtime. |
| Organize routes across Bays, standalone harnesses, containers and pinned Herdr/Rex panes | Session Map | Optional, independently installed. Owns groups, aliases, bindings and focus, not Bay lifecycle or terminal ownership. |

Keep Session Map in its own repository. A Bay-only user should never have to import a map. Conversely a picker user should not have to enter another picker: Enter on a Bay route still hands its current pane to `bay open --id ID`. A future **Manage** action may invoke `bay -i --id ID` after feature detection, never parse screen output. That selects one row without opening it. No shared Go package, mirroring of folders or automatic editing of the user's map. A map alias doesn't rename a Bay; a missing route offers repair, never fresh enrollment. A local unconfined entry is never a fallback. Do not scan, steal, resize or close other Herdr panes. Focus is an explicit Session Map action for an already approved presenter binding.

## Two minutes in the console

```text
 Bay    All 4   Running 2   Attention 1                   / Find    ? Keys
 ──────────────────────────────────────────────────────────────────────────
   Workspaces                 │ Atlas · 7fe52cde                Running
 > Atlas       OMP   Detached │ Overview  Sessions  Changes  History  More
   Docs        Pi    In use   │ Draft Mode — Copy Workspace
   Parser      Shell Stopped  │ Edits stay here until Apply
                              │ Process sandbox · balanced
   Tools       OMP   Repair   │ Destination   /projects/atlas
                              │ Terminal      OMP · detached · 0 viewers
                              │ Last point    cp-018 · Manual · verified · 6m ago
                              │ Host changes  Not compared
 ──────────────────────────────────────────────────────────────────────────
 Enter Attach   Tab Details   p Plan   c Checkpoint   : Actions   q Quit
```

1. Run `bay -i` in a fresh Herdr pane. The list is populated from registrations, not directory scans. `/atl` filters by name. Enter accepts the search, the next Enter attaches to Atlas. If already selected, a single Enter suffices. Keep an explicit action verb in the footer.
2. See the same OMP conversation and pending work. Detach using the visible provider hint (today, guest tmux `Ctrl-b`, then `d`). Return to the same row, tab, filter and scroll position. An ordinary non-console open returns to the shell instead. The agent can continue after detach.
3. Pick Docs. Someone has the keyboard. Enter shows **Watch / Request control / Open separate shell / Cancel** with [inline explanations](#joining-an-occupied-terminal); it does not inject keys or claim the session. Watch only after an explicit choice. See [two terminals](#two-terminals-one-keyboard) below.
4. Pick Parser. **Start** prepares the runtime without starting the configured agent. **Open** handles both startup and entry. Stopping it later releases runtime resources but keeps its files and history. `q` exits the library, not the running workspaces.
5. Pick Tools. **Repair** explains the missing or inconsistent state and offers inspection, verification, or recovery from a known copy. No startup, reset, re-clone or fallback to an unconfined shell.

**History → Save** offers Workspace, Host or Paired coverage and an independent Include session choice. Explain unavailable options on focus. Show **Protected** on Beginning initially, then on the [last matched Apply](checkpoints.md#last-matched-apply). Show the released point’s rolling status, any host component, each point's coverage, and what restoring it will affect. **History → Storage** separates Keep newest N (default: 3 plus one protected point) / Keep all from the destructive **Start new history** action. Show [storage settings](checkpoints.md#checkpoint-storage-settings), compression and deduplication savings, charged bytes versus budget, disk usage, reclaimable bytes and pending cleanup separately. Show **Pinned** independently of **Protected**, offer a pinned filter and explain on focus why a point survives expiry. Preview affected IDs before unpinning or lowering limits. Reset lists blocking pins; never unpin implicitly. Follow the [checkpoint coverage](checkpoints.md#choose-checkpoint-coverage), [retention](checkpoints.md#limit-checkpoint-history) and [reset](checkpoints.md#start-new-history) reviews; never make a destructive action the default.

**History → Restore** defaults to a review, never execution. For an encrypted native point, offer Everything, Workspace only, Conversation only and Open as a new Bay. Describe the host-write boundary, fresh conversation ID, selection and failure order on focus. Incomplete points show a warning rather than offering a missing conversation. [Managed capture and portable key instructions](../reference/rust.md#encrypted-conversation-checkpoints).

### Layout, discovery and keyboard

- Full width (at least 100 columns): list plus detail; 60–99: single pane with Tab between list and detail, persistent name and mode; below 60 columns or 12 rows: compact list and safe read-only summary, ask to enlarge before approvals. Never truncate the only distinguishing part of a name, path or ID in a confirmation. Wrap and scroll complete values; include source and destination on the same review screen. Hide optional columns before hiding status. Support `NO_COLOR`, text labels, plain ASCII substitutes and no mouse dependency.
- Initial selection: explicit ID, then the unique binding of the current directory, then first row by case-folded name and ID. Unknown explicit ID: report it and don't target another row. Show all registered local Bays, including stopped and broken ones; retired entries have a separate filter. Remote owner is informational until an explicit authorized route is chosen. Never wake or contact peers while browsing. No automatic enrollment of the current directory.
- Empty library: **Create**, **Import recovery kit**, **Help**, **Quit**. Distinguish missing library, permission failure, unreadable record, stale runtime and zero search matches. Offer **Clear filters** for the last. Keep corrupt rows visible for repair without blocking healthy ones. No writes just to view an empty library.
- `/` searches display name, short ID, known entry name and tags, never transcripts, file contents or secrets. `Esc` restores the previous query. `f` selects All / Running / Detached / Stopped / Attention / Retired; mode and barrier filters intersect. Show visible vs total. Default sort by name; recent activity is optional, unknown last. Freeze order while navigating; refresh metadata in place by identity, never by line number. If a selected row vanishes, disable its actions until reselection.

| Key in console, outside text entry | Meaning |
|---|---|
| Up/Down or j/k; Home/End | Select row or item. Browsing never opens a terminal. |
| Tab / Shift-Tab; `[` / `]` | Change pane; previous/next detail tab. |
| Enter | Perform the displayed primary navigation action. In dialogs activate only the focused choice. Never accept a destructive action by pressing Enter twice. |
| `p` / `R` | Preview next open without executing it / refresh observed state, not repository content. |
| `n` / `s` / `S` | New Bay wizard / Start / review Stop. No Stop-all key. |
| `w` / `c` / `a` | Watch a selected live terminal / name and save a checkpoint with space feedback / review Apply. Use `:` → Absorb for incoming changes. No write on opening a form. |
| `:` / `?` | Search named actions with reasons for disabled entries / contextual key guide. `:` is not a shell. |
| `Esc` / `q` | Back or cancel one level / quit at library root. Ctrl-C cancels an unsubmitted prompt or exits the root. No implied stop. |

In search/forms, printable keys are text. During attachment the terminal application owns keystrokes, including `q`, `/` and Ctrl-C. Restore terminal mode, cursor, paste handling and alternate screen after detach, error, interrupt, suspend/resume or terminal loss. A non-TTY invocation fails before work with a pointer to `bay list` and `bay status ID`; never present interactive approval through redirected streams. `-i` is a top-level mode, mutually exclusive with verbs and output flags. Do not change bare `bay` semantics.

## What is running?

Keep these identities separate: **Bay** (durable files and UUID), **run** (one runtime epoch), **terminal** (one PTY and input stream), **client** (one attachment), **conversation** (native harness history). A detached terminal may be busy; a running runtime may have no terminal. An old conversation is not proof of a live agent. Don't call the agent idle, healthy or saved based only on runtime liveness.

| Verified state | Enter from library | Other choices and limits |
|---|---|---|
| Stopped, intact | Open approved entry | Start without entry, inspect history, change settings. Preview any changed permissions first. |
| Starting / stopping / moving / restoring | View operation | Show progress and safe cancellation points; never submit a duplicate. |
| Running, no terminal | Open entry | Show configured argv and cwd, or manual shell. A completed or uncertain one-shot gets **Inspect result**, never implicit replay. |
| Running, one detached terminal | Attach | Resume this terminal, not a new process. If it exited during selection, refresh; no replacement. |
| Running, controlled | Choose how to join | Watch, request control, open a separate shell, or cancel. Unsupported options show why. |
| Several terminals | Choose terminal | Show exact IDs, type, controller and viewers; no guessing the most recent. |
| Needs unlock / permission review | Review locally | No remote prompt, agent approval or credential echo. Cancel leaves state unchanged. |
| Missing history, unknown owner, broken disk, stale or contradictory evidence | Inspect and repair | No automatic start, Apply or adoption; do not equate unknown with stopped. |
| Retired or moved | Inspect receipt | Recovery and ancestry only. Never launch a second writer. |

**Start** checks owner, admission, grants and any required pre-write points before a runtime can modify files; no terminal or conversation is created. **Open** runs those same checks if cold, then the configured entry. Native OMP/Pi require exact recorded history when expected. **Attach** targets a specific live terminal only. **Detach** drops this client, not the child. **Stop** shows all affected sessions, viewers, running jobs if known, unverified state and possible unsaved buffers. Default Cancel. Require owner authorization, separately acknowledge other clients and notify them before quiescing. Fence new input, capture durable state, stop gracefully and verify termination. A timeout is not success; show partial progress, recovery and retry. Never convert a failed stop into a kill. No forced stop in the first console release.

### Stop a Draft and come back

**Stop ends the run, not the Draft.** Use the same review from an interactive Stop and the console’s `S` action. Example with illustrative counts:

```text
Stop Defra · 7fe52cde?
Draft Mode — Copy Workspace

Since checkpoint cp-018: 12 modified · 3 added · 1 deleted
2 active jobs · 1 attached terminal · 0 viewers

Your Draft stays on disk. Your original folder won’t change.
Processes will end. Save open buffers before stopping.

Minimal · Saves one checkpoint before shutdown.
[ Checkpoint & Stop ]   [ Cancel (default) ]
```

Label the comparison point and time. These are workspace differences, not a Git status or a claim about the host. Show **Not compared** or **Unknown** for unavailable counts. Never wake a guest or run repository code to populate this screen. In Live Mode say **Original Workspace — changes already affect the host folder** instead. Show the same full explanations on hover and keyboard focus; review affected clients again if occupancy changes.

| Choice | Consequence |
|---|---|
| **Stop** (only when `on_stop` is disabled) | End the runtime gracefully without a new checkpoint. Keep durable files. Never Apply, Absorb, reset or Git push. |
| **Checkpoint & Stop** | Default stop action under Minimal, Balanced and Frequent. Also available explicitly under Manual. Capture one **Before stop** point, not two. Show the reason and any point expiring under the [retention limit](checkpoints.md#limit-checkpoint-history). After authorization, exclude writers, capture and verify it, then proceed to shutdown. If no consistent capture is possible or storage is insufficient, release the pause, report failure and do **not** fall back to Stop. If shutdown fails afterward, keep and show the checkpoint ID and actual runtime state. Retry without another save only while writers remain fenced. |
| **Cancel** | Close the review without saving or stopping. Keep the terminal, processes and files as they were. Choose **Detach** instead to leave the agent working. |

The stop checkpoint is a new recovery point, not what makes the Draft persist. Stop never moves protection. Apply reports the new protected ID only after verifying that the whole host project matches the current Draft; otherwise show the reason protection stayed put. Modified, staged, untracked and ignored files, installed tools on durable volumes, saved conversations, configuration and checkpoints survive. RAM, running commands, terminal processes, temporary mounts and unsaved buffers do not survive a successful stop. Neither choice guarantees an application flushed its in-memory work. A checkpoint covers the [project tree](checkpoints.md#coverage-and-storage), not the entire private home.

**Reopen:** `bay` in the binding or `bay open --id ID` starts the same persisted Draft, not a new seed, a restore of the last checkpoint or a fresh Git clone. Verify an opening checkpoint only when enabled and follow the configured shell or exact conversation entry. Missing durable state leads to recovery, never reseeding. A missing host source alone does not invalidate a self-contained Draft. If an authorized comparison detects host changes while stopped, show **Host changed · Review changes** without blocking normal work. Never infer read permission from an Apply destination. If the source is unavailable or not authorized, show **Not compared**. Neither side updates automatically. Use [Resolve](checkpoints.md#resolve-conflicting-edits) for conflicting paths.

## Joining an occupied terminal

Show the Bay name, terminal ID, agent, controller and viewer count from verified metadata. Keep **What would you like to do?** and all four options visible. Place the complete description of the highlighted option beside the list, or immediately below on narrow screens. This is persistent inline help, not a tooltip that times out. Never show the other terminal's output as a preview.

| Option | Full explanation shown on hover or keyboard focus |
|---|---|
| **Watch** | See this terminal’s output as it happens. You cannot type, paste or resize the other person’s terminal. They keep control. Leave the view to return here without interrupting their work. Watching never grants control. |
| **Request control** | Ask the current controller to hand you the keyboard for this same session. They keep control until they approve and Bay completes the required checks, including a checkpoint when enabled. If they decline or the request expires after 30 seconds, nothing changes. On success their terminal leaves the session; the agent keeps running. |
| **Open separate shell** | Start a new command prompt inside this same Bay, without joining the agent’s terminal or starting another agent. You share the workspace, processes and permissions. Your commands can change files the agent is using. For independent edits, fork the Bay instead. |
| **Cancel** | Return to the previous screen or calling terminal. No request is sent, no new shell opens and the current session keeps running. |

Append the actual consequence to **Open separate shell**: “Live Mode — Original Workspace: edits immediately change `<absolute folder>`” or “Draft Mode — Copy Workspace: edits affect this shared copy, not the host destination until Apply.” Make the same consequence visible during control handoff. For a remote or unsupported terminal never substitute a local shell.

**Interaction rules**

- Start with **Cancel** focused and its explanation visible. Up/Down, j/k and Tab/Shift-Tab change focus and explanation immediately. Pointer motion over a row previews that row’s description immediately without moving keyboard focus. Show a distinct preview marker. Leaving the list restores focused help. Any keyboard navigation clears hover preview. If preview and focus differ, Enter first restores focused help without activating anything.
- Click or tap a row to focus and explain it, not execute it. Enter on the focused choice or an explicit action button activates it. Ignore the opening key repeat. Esc cancels. No action, network request, terminal attachment or checkpoint on hover, focus or scrolling. Inside an attached application do not intercept its mouse or typing for console help.
- Keep disabled choices discoverable by keyboard and pointer. Show the **same full explanation** plus a specific reason and next step, for example “Watch unavailable: this provider cannot prevent input. Ask the controller to detach.” Block activation. Missing handoff support must not silently evict the controller. Revalidate occupancy, permissions and terminal identity on submit; if changed, cancel the stale action, explain and refresh rather than joining a different terminal.
- Without mouse tracking, use exactly the same inline text on keyboard focus. Wrap long paths, keep the option name visible and allow help scrolling with Page Up/Down. Never truncate consequences or require color or a pointer. If the screen cannot fit a review, permit help and Cancel only until resized. Restore the caller’s terminal settings on exit.
- Acceptance: exercise all four options by hover, keyboard and tap, including disabled states. Test pointer parked over a different row, resize, mouse disabled, held Enter, Escape, lost controller and expired authorization. Confirm the correct complete text appears before action and that merely exploring the menu creates zero clients, shells, checkpoints or requests.

## Two terminals, one keyboard

**Decision:** at most one input controller per terminal. Other approved clients may watch. This is not a second workspace writer lease, a guarantee of filesystem serialization, or permission for the watching user to run commands. An independent shell would share files, processes and grants with the agent. Offer it only as an explicit **New shell** if the backend and policy allow, explain that risk, give it its own PTY, and never resume the same conversation in it. For independent edits use a separate Bay fork. Concurrent agent processes writing one native history are not supported.

| Situation | What the user sees | What Bay must enforce |
|---|---|---|
| A controls, B opens | “In use · 1 controller. What would you like to do?” | No auto-attach, silent eviction, second agent or resize. No transcript preview in the list. |
| B watches | Persistent **Watching · input disabled** and local Leave action | Only authorized output. No input, paste, mouse, terminal replies, clipboard, focus or resize forwarded. Leave affects B alone. No automatic upgrade. |
| B asks for control | A gets a trusted out-of-band request with client identity; allow once or decline. Expires after 30 seconds. | Keep A in control through approval and the configured checkpoint; only then transfer the input lease. If the backend has no trusted prompt, have A detach deliberately and B explicitly retry. |
| A approves | Both see who now controls. A returns to the console, not silent monitoring. | Pause forwarding, drain/discard pending input at the boundary, invalidate A, grant B a new generation, then accept B's size/input. Neither side replays buffered keystrokes. |
| A disappears | “Checking connection”, then “Detached” only after confirmed fencing | Never grant B on silence alone. Reconcile the old stream and generation; otherwise leave input blocked. An abandoned lease requires a verified owner recovery, not time-based theft. |
| A and B race to open | One wins; other gets In use or refresh | Serialize launch and terminal reservation. One run and one entry. Lost acknowledgement returns the existing outcome. |
| Stop or migration begins | Request cancelled; visible reason | Revoke pending claims before quiesce. Old clients cannot type after restart, rename retargeting or owner change. |

With [Frequent](checkpoints.md#checkpoint-frequency), each writable open, reattach or approved control handoff creates [one verified checkpoint](checkpoints.md#what-is-saved-and-when) before launch or transfer of input. Show its ID. Watching, asking and declining create none. A handoff is not also an open. If capture fails, keep the existing controller and agent running and refuse the new attachment. Detach does not quiesce the workspace.

## Idle shutdown

**Keep detached work running. Stop a verified empty runtime. No timer by default.** These are independent settings in the proposed host-side `bay.toml` or a reviewed profile. An explicit per-Bay value overrides that key in the profile. Missing keys use the defaults below. Show each effective value, its source and the provider's monitoring capability in **Settings → Lifecycle**.

```toml
[lifecycle]
on_detach = "keep"
on_empty = "stop"
idle_shutdown_minutes = 0
```

| Event | Default | Alternative |
|---|---|---|
| Last terminal client disconnects | `on_detach = "keep"`: leave shells, agents and jobs running, even after a pane or transport disappears. | `"stop"`: on deliberate last detach offer the normal Stop review before disconnecting. Cancel keeps the attachment. A lost connection is not approval to terminate work. |
| Last workload exits | `on_empty = "stop"`: gracefully stop only after proving no work remains. | `"keep"`: leave the runtime ready for the next open. |
| Verified inactivity after detach | `idle_shutdown_minutes = 0`: no time-based stop. | A positive whole number, e.g. `90`, opts into graceful shutdown after that many continuously verified idle minutes. |

Reject invalid values. To keep a Bay running until explicitly stopped, set both event policies to `"keep"` and the timeout to `0`. Closing `bay -i`, releasing control during handoff or losing a viewer is not a request to shut down. Explicit **Stop** remains available regardless of these settings.

**Empty is not detached or quiet.** An open shell, Vim buffer, agent waiting for input, worker, build, development server, scheduled user task or pending operation keeps a Bay nonempty. If the shell exits first, keep monitoring the remaining jobs; evaluate again when the last one finishes. Ignore only identified provider infrastructure such as the guest init and Bay supervisor. Never infer emptiness from CPU usage, a missing PTY, a PID count or one disconnected client. `bay start` intentionally boots without an entry: arm the empty rule only after work has started and transitioned to empty. Do not stop in the gap between an agent exiting and its configured successor shell starting.

**Safe shutdown:** the trusted monitor must outlive the console. Unknown activity, a stale run identity or an incomplete process census means **keep running** and explain why automatic stop is unavailable. Idle is distinct from empty: a provider may attest an inactive, safely stoppable session, but elapsed time alone cannot prove a shell has no unsaved work. Require no clients, pending requests, unsaved state, jobs or active transfers for a timed stop. Use monotonic elapsed time; reset on activity, monitor interruption, sleep or lost evidence. Display the deadline and **Keep running** to reset it.

If empty and timed rules coincide, issue just one stop. Under the lifecycle lock revalidate the epoch, block new work admission and recheck occupancy before quiescing. A competing open, handoff, new job or changed evidence cancels the automatic decision. If the provider cannot exclude racing work, do not auto-stop. Flush durable storage, verify the configured pre-stop point (enabled by default), then verify shutdown and record the reason. Never force-kill, silently skip a required save or repeatedly retry a failed capture. On failure surface the observed state, not a false success. Reopen the existing durable Draft as described [above](#stop-a-draft-and-come-back). Require the [lifecycle and crash recovery drills](../acceptance.md#draft-lifecycle-and-crash-recovery) before enabling a provider.

### Verified-empty grace for integrations

**Approved extension · W4, not a current configuration guarantee.** A trusted integration such as Gentrix may offer a grace period after the last workload exits. This is an optional delay to the existing `on_empty = "stop"` rule, not an idle timeout, process lease or permission to terminate a detached workload. Standalone Bay retains zero grace, no idle timer and the existing verified-empty rule.

```toml
# Example of the reviewed Gentrix preset, not a new global default.
[lifecycle]
on_detach = "keep"
on_empty = "stop"
empty_grace_seconds = 600
idle_shutdown_minutes = 0
```

- **Resolve once per run.** Use the trusted integration identity and approved launch profile, not an environment variable, workspace hint or current viewer. A client can propose a preset, never replace an explicit Bay policy. Explicit Bay settings, including zero or `on_empty = "keep"`, win. Apply the integration preference only when opted in and not overridden. Reject negative, fractional and overflowing durations. Show requested and effective values, provenance and any inactive reason. If the provider cannot monitor or delay safely, report unsupported rather than silently stopping early.
- **Separate clocks.** Gentrix owns its recoverable-close window (for example 600 seconds). Bay owns the verified-empty clock (also optionally 600 seconds). Closing a tab only detaches its client. If Gentrix releases a still-running shell after its window, the Bay clock starts only when the shell and all other work actually end. If work ended independently, count from that verified transition, not the UI deadline. Never assume a fixed 1,200-second shutdown or use `idle_shutdown_minutes` as a substitute.
- **Arm only after work.** The host supervisor observes a nonempty → verified-empty transition, stores the run epoch and monotonic deadline, and shows the remaining time and reason to every client. An empty `bay start`, a quiet program, client loss or the gap before a successor shell cannot arm it. A different client attaching does not install a new policy. Explicit host Stop and emergency controls remain separate.
- **Cancel on uncertainty.** A new job, open, handoff, changed policy, suspend, monitor loss, uncertain occupancy or active [group transfer](workspace-groups.md) cancels the pending decision. Never count an unobserved interval. After interruption require fresh proof of prior work and continuous emptiness for a full new interval; if unavailable, keep running. A transfer hold must not release a source fence or race retention. A timed idle decision cannot bypass the empty grace for an empty runtime.
- **At expiry** take the lifecycle lock, revalidate the run, policy and occupancy, exclude competing work and issue at most one graceful stop with reason `empty`. Follow the configured pre-stop checkpoint gate exactly once, even when a second shutdown trigger arrives. Under Minimal a failed save blocks ordinary shutdown, retains recoverable state and reports the error. Do not force termination or spin on retries. A new open after a committed stop reopens the same durable workspace.

**Example:** at 10:00 a Gentrix tab closes. At 10:10 its recoverable-close window ends, but a build still runs. At 10:14 the last job exits. With verified emptiness throughout, the earliest empty-triggered stop is 10:24. An open at 10:23 cancels it. An agent waiting for input would have prevented it from starting.

**Qualification:** use a controllable monotonic clock and a real supervised session. Compare standalone zero, explicit keep, explicit zero overriding a preset, invalid durations and the opted-in preset. At 599 seconds require no stop; at 600 require one verified checkpoint and stop under Minimal. Test a new job at the boundary, late client disconnect, two concurrent clients, monitor restart, sleep, missed activity, idle collision, transfer hold, checkpoint exhaustion and reopening after both successful and failed stops. Verify an unrelated Bay remains unaffected. A client-side sleep followed by `bay stop` is not equivalent.

### Why not just attach twice?

[Today's host open](../../internal/app/cli.go) boots or reuses a project, skips launch if live and attaches after the project operation. [The guest](../../internal/guest/terminal.go) releases its launch lock before ordinary `tmux attach-session -t =bay`. A lock around creation does not arbitrate input for the lifetime of a terminal. Read-only clients and coordinated handoff are **not** currently enforced. Do not assume the second terminal is safe for observation today.

**Isolated PTY experiment:** Arch Linux tmux 3.8-1, clean environment, disposable socket, `/dev/null` config, one session named `bay` running `cat`, two independent pseudo-terminals. Attach the first at 110×33 and second at 64×20. Type distinct lines through the client PTYs, inspect captured pane text and window dimensions, detach the second with its own prefix then `d`, and count remaining clients. Repeat on a fresh server with `-r` for the second client. Never target a user's socket.

| Second client | Lines reaching `cat` | Window excluding status row | Clients after second detaches |
|---|---|---|---|
| Normal | Both | 64×19 | 1 |
| `attach-session -r` | First only | 110×32 | 1 |

This tests tmux behavior, **not** an installed guest image, a Bay-to-VM transport, or secure handoff. The [tmux manual](https://man.openbsd.org/tmux.1#attach-session) describes `-r` as `read-only,ignore-size` and permits some client bindings. Use it as defense in depth where supported, not as host authorization. [Zellij Watch](https://zellij.dev/documentation/controlling-zellij-through-cli.html#zellij-watch) provides a useful distinct spectator precedent. [Lazygit's key map](https://github.com/jesseduffield/lazygit/blob/master/docs/keybindings/Keybindings_en.md) informed context-specific actions, help, search and refresh; unlike a repository browser, this screen must yield the whole terminal to an interactive program. Do not broadcast activity or seize the current client's pane.

## Detail views and decisions

- **Overview:** name, short and full ID, owner/location, mode, real writable root, actual barrier and engine, network, selected profile revisions and drift, last verified point and backup, observations with timestamps. Distinguish pending configuration from enforced policy. Show resource figures only with source, age and scope; unknown is not zero. Don't add shared memory twice or label a disk ceiling as consumed storage.
- **Sessions:** one row per observed terminal, main entry first. Distinguish detached, controlled, watchers and completed command results. Native conversation references are separate, only inspect metadata on request. No auto-scroll through private content, background terminal capture or implicit login. Filter by running across the library; expose all observed sessions without starting stopped Bays. For providers without a census display **Unknown**, not an empty roster.
- **Changes:** compare on demand; show comparison time, both endpoints and excluded paths. Live Mode — Original Workspace → edits affect the host immediately; inspect or restore. Draft Mode — Copy Workspace → review [Apply](checkpoints.md#apply-copy--host-folder), optionally from a checkpoint. Use [Resolve](checkpoints.md#resolve-conflicting-edits) to review conflicts. For the reverse direction review [Absorb](checkpoints.md#absorb-host-folder--draft) from an approved host source. No destination → configure one separately. Git Push and peer proposals are separate permissions; never chain them to Apply. No hidden `git fetch`, editor execution or watcher-triggered apply.
- **History:** Protected, Beginning if retained, manual saves and automatic points labeled by trigger by event sequence; verify coverage, inspect diff, extract, restore selected scope, undo via separate operation receipts. Keep existing Git bundle evidence under its own label, never under complete snapshots. Display backup and restore drill status independently. No destructive delete shortcut.
- **More:** settings and profile provenance, barrier/mode migration, [inputs](protected-inputs.md), [channels](peer-channels.md), transfers, jobs, diagnostics and receipts. Expose only supported operations; visibly explain missing capabilities. Agent content is data, never a host prompt, control sequence, editor or command. Avoid storing sensitive paths, native prompt text, bearer material or captured screens in logs.

### Guided actions

1. **New:** name → Live Mode — Original Workspace or Draft Mode — Copy Workspace with consequence and actual source → entry and recipe → compatible barriers with reasons → access summary → enrollment review. Require explicit approval of writable paths, disclosure, resource costs and denied requirements. Verify Beginning before first write. Offer **Create stopped** and **Create and open** separately; no open after a failed step. Resume interrupted creation by operation ID. A missing Live Mode folder never becomes a Draft automatically.
2. **Rename:** validate label, show old → new and stable ID, reject duplicates, commit under the metadata lock; preserve selection, attachments and history. Do not change a route alias or filesystem path. A stale action reopens review, never targets a newly matching name.
3. **Edit settings:** show effective values and their sources, compare proposed vs running policy, highlight new permissions, validate on the trusted host, and require explicit approval. Show **Next start** for deferred changes; effective revocations must be immediate or the affected work stopped. Never load a host config from the project.
4. **Move, switch mode or change barrier:** separate reviewed plans. Show protections lost, unsupported tools, estimated storage, path differences, safety backup and rollback. Reconcile conflicts first, stop once, stage and verify, fence the old writer, commit, leave stopped. No automatic downgrade or simultaneous writer. See [migration](workspace-contract.md#proposed-conversion-workflow).
5. **Activity and failures:** show operation ID, target, current phase, last observation, retryability and a concrete safe next step. Hide or cancel only before the documented commit boundary; closing a view isn't cancellation. Allow leaving a running job only when its independent owner can continue or recover it durably. After lost replies reconcile the recorded result before retry. Never report success from queued intent.

## Implementation and release gates

Use one domain service behind the existing CLI and the console. The console reads typed snapshots and submits the same validated operations; it never parses colored output, edits runtime files, invokes shell-built commands or maintains a parallel permission engine. Preserve existing project slugs until the [UUID migration](workspace-contract.md#one-vocabulary-one-identity); expose the real stable identifier in use. Every mutating request includes selected identity, expected owner/generation, policy and state revision, expected epoch and terminal where relevant, and a unique operation ID. Bind plan approvals to exact inputs and revalidate under lock. An authorization prompt lives in trusted host UI, never a guest-drawn pane.

Read one cheap local inventory on entry. Refresh observed local metadata on focus and every five seconds while visible, coalesce duplicate requests, limit detailed probes to the selected row, and mark stale after two missed intervals. Never boot, acquire control, probe remote services or calculate full filesystem diffs to render the list. Pause polling during terminal handoff. Refresh on return. An event stream may supersede polling but must reconcile gaps. UI freshness never replaces a fresh action check. Hide raw guest escape sequences, bound output and use cell-aware clipping for wide/combining characters.

For multi-client support, a trusted per-run terminal owner must mediate the stream across **all** entry points, including bare Bay, direct CLI, the console, remote adapters and Session Map. A UI-only mutex is insufficient. Hold the active stream and input generation outside agent control. Allow one controller via atomic compare-and-swap; bind clients to authenticated principal, Bay, epoch, terminal and generation. Reject stale messages, invalidate on stop/ownership change, drop slow observers rather than block writers, and expose no controller socket to the guest. Verify that no alternate attachment path can claim equivalent control. Use authenticated, output-only rendering for Watch; disable it rather than reuse a writable client when unavailable. This is input coordination, not isolation from an application already running in the Bay.

| Release slice | Proof required before exposing actions |
|---|---|
| 1 · Library and plans | Disposable empty, large, stale, broken and mixed registries; no VM or account wakeups. PTY at 120×35, 80×24 and 50×10, resize, monochrome, wide names, redirected I/O, exact selection across refresh and duplicate labels. Verify both aliases and direct open unchanged. |
| 2 · Lifecycle and return | Same handlers as CLI. Check cold/warm, Start without entry, one-shot exit, missing history, failed boot, concurrent opens, stop refusal, disconnect and restored terminal settings. Test Cancel, Stop and Checkpoint & Stop with a dirty Draft. Check saved files after cold reopen with a changed or missing host folder, capture failure without shutdown, and stop failure after a successful save. Enforce single-controller reservation before enabling attach; unknown occupancy cannot mean free. |
| 3 · Watch and handoff | Two real host clients per supported provider. Confirm no viewer input or resize, no second process, separate detach, denied watch, timed-out request, simultaneous approval/stop, lost controller, stale packets, one checkpoint before successful control transfer under Frequent and none under Minimal, no old writer after handoff. Include direct CLI vs picker, not only two consoles. |
| 4 · Changes and recovery | Gate on actual snapshot support. Drill Live and Draft modes, no target, older point, conflict, host deletion, interrupted Apply, undo after later host edit, full reserve, restore and migration. Confirm no push or permission change. |
| 5 · Optional routing | Independently test Session Map → Bay by ID, missing/older CLI, renamed route, focus without launch and return to the original pane. A Bay-only install must pass without Session Map. |

These are release tests to run when implemented. The two-client tmux experiment above is the only new runtime evidence on this page.
