# Session Map

Run `session-map` in an existing Herdr pane or a normal Linux terminal. The picker uses that terminal; it does not create another pane, start a multiplexer, or need access to a Herdr socket. Selecting a Bay project replaces the picker with `bay open --id PROJECT`. Selecting **LOCAL UNCONFINED** runs a machine-authorized program as your host user. A local-only map works without a Bay executable, service, or VM.

## Create a tree

Build `go build -o /your/bin/session-map ./cmd/session-map` from the `bay/` module; choose an existing directory on your `PATH`. The default map is `$XDG_CONFIG_HOME/session-map/map.json` (normally `~/.config/session-map/map.json`). There is no automatic lookup in a checkout. Put `--map FILE` **before** the command to use a different portable map, including when launching the TUI.

```sh
session-map init
work=$(session-map add group Work)
services=$(session-map add --parent "$work" group Services)
api=$(session-map add --parent "$services" bay 'Payments API' payments)
notes=$(session-map add --parent "$work" local 'Research notes')
session-map bind "$notes" "$HOME/notes" -- /bin/bash --noprofile --norc
session-map
```

`payments` must be an enrolled Bay project to open. `$HOME/notes` must be an existing directory; no folder is required for a Bay entry. `add` writes a newly generated 32-hex **map entry ID** to stdout. This is independent of the **Bay project ID**, the display name, and any folder or conversation ID. Group names, including `/`, are literal labels. Siblings are sorted by name, not interpreted as filesystem paths.

| Key | Action |
| --- | --- |
| Up/Down or `k`/`j` | Move through visible rows; scroll at the viewport edge. |
| Right or `l` | Expand a group; if already expanded, enter its first visible child. |
| Left or `h` | Collapse the selected group, or move to the parent. |
| `/` | Filter names and Bay IDs (case-insensitive); matching ancestors are visible even in collapsed groups. Matching a group includes its descendants. |
| Enter | Apply a filter while editing; otherwise toggle a group or open a leaf. A bound local target shows cwd and argv and requires a second Enter. |
| `n`, then `y` | Review and confirm **fresh enrollment**, only for a recipe-only project with matching local approval. Enter cannot confirm enrollment. Esc cancels. |
| Esc | Cancel a local launch, or clear the filter. Clearing restores normal expansion. |
| `r`, `q`, Ctrl-C | Refresh Bay status, quit, or cancel the picker. |

The tree uses an alternate screen. On selection it restores the terminal, leaves the alternate screen, then executes the target in the same pane; exiting the target returns to the calling shell. `session-map open ENTRY` skips the picker/second confirmation and uses the same routing and machine authorization. Herdr detach and Bay guest persistence are different operations: [Herdr's session state reference](https://herdr.dev/tui/docs/session-state/) describes what survives a detach or server restart. Session Map does not capture or replay terminal history.

## Edit without changing identity

```sh
session-map list                      # ID, indented name, kind/status
session-map list --json               # JSON array including parent IDs and status
session-map rename "$api" 'Ledger API'
session-map reparent "$api" "$work"    # omit the group to move to root
session-map retarget "$notes" bay notes  # after enrolling notes in Bay; drops old local approval
session-map retarget "$notes" local   # returns as an unbound local entry
session-map remove "$notes"           # rejects non-empty groups
```

Renaming/reparenting preserves the entry ID and its binding. `retarget` changes only routing: it neither migrates files/conversations nor enrolls or deletes a VM. Removing a local entry drops its binding, not its files. The CLI rejects duplicate IDs, duplicate Bay project targets, missing/non-group parents and cycles. A map is capped at 4 MiB, 10,000 entries, and 64 nested groups. CLI writes serialize and atomically replace the file. `init` will not overwrite anything.

For a shareable starting point, copy [work.json](../../examples/maps/work.json). The v1 top-level fields are `version: 1` and `entries` (array). Each entry has `id`, `name`, `kind` (`group`, `bay`, `local`), optional `parent` (a group ID), and `bay_id` for Bay targets. Bay leaves may also carry a `repo` HTTPS URL and `recipe_sha256` pin together. **No host path, argv, checkout, recipe body, or hook belongs in the portable map.** Unknown fields are rejected.

## Authorize local execution on this machine

```sh
session-map bind ENTRY '/absolute/or/relative/cwd' -- /absolute/program 'one argument' another
session-map bindings                 # JSON keyed by entry ID: local argv/cwd or recipe approval
session-map unbind ENTRY
```

`bind` accepts an executable by absolute path and exact argument boundaries, not a shell command string. It may replace a previous binding. Spaces, wildcards, and shell metacharacters inside arguments are passed literally; quote them in your invoking shell. No interpreter is added. Bind only a trusted executable and review its arguments, working directory and startup behavior. Explicitly authorizing an interpreter, repo hook, plugin-enabled editor, or agent still gives it **all of your user authority**. Avoid putting credentials in argv. No file permission protects you from other unrestricted processes already running as your UID.

Bindings are private to the operator under `$XDG_STATE_HOME/session-map` (normally `~/.local/state/session-map`), scoped to the **absolute map filename + entry ID**. A copied or moved map at a different filename cannot replay those approvals. Protect the state directory **and its ancestors**; its directory and binding files must be owned by you with no group/other access. Keep the authorized map path under operator control; another file substituted at that exact path can reuse IDs to refer to *previously authorized* commands. A changed/revoked target discovered while the picker is open is not silently launched. The local program gets the normal host environment. A portable file is not an authorization or a backup of these bindings.

## Preview folder labels

```sh
session-map import-folders --parent "$work" "$HOME/projects"
session-map import-folders --parent "$work" --apply "$HOME/projects"
```

Preview returns a JSON array of proposed names without editing the map. Apply adds **unbound** local leaves and prints their IDs. Both read only the named directory's immediate children. Hidden entries, non-directories, symlinks, and sibling labels already present are skipped. There is no ongoing scan, implicit `bind`, recursive home search, Git operation, or script execution.

## Fresh enrollment from a portable map

**Restore a backup if you need prior work.** A recipe rebuilds a new project from Git and approved guest settings. It does not restore dirty files, attachments, or conversations. Transfer the map and obtain the reviewed Bay recipe separately; do not include credentials in the public URL or map.

```sh
# Map author: review a Bay v1 JSON recipe with a pinned image. For a reproducible
# Git revision, also pin its "commit"; otherwise enrollment uses current remote HEAD.
recipe=/absolute/path/to/reviewed.json
# For an existing public-source project, `bay recipe payments` emits its v1
# recipe (including the enrolled revision and image); review before distributing.
digest=$(sha256sum -- "$recipe" | cut -c1-64)
session-map recipe --repo https://github.com/OWNER/REPO.git --digest "$digest" "$api"

# Destination: install/register the exact image and any required profile in Bay,
# review the recipe bytes, URL and Bay ID, then authorize a local file explicitly.
session-map list --json
session-map bind-recipe "$api" /absolute/path/on/this/machine/reviewed.json
session-map enroll --fresh "$api"
# Only after successful enrollment:
session-map open "$api"
```

`recipe` stores **only** the public HTTPS URL and lowercase SHA-256 on the selected Bay leaf. `bind-recipe` accepts an absolute regular file (not a final symlink, at most 64 KiB); it checks the pin and records approval for **this map path, entry ID, Bay ID, URL and digest**. No browsing or enrollment downloads a recipe or searches for a host checkout. The URL must use a DNS hostname and contain no userinfo, query, or fragment. Only authorize a repository you know to be public and trustworthy: syntax cannot prove public accessibility or DNS routing.

`enroll --fresh` requires a successful registry list with that Bay ID absent. It checks local approval and recipe bytes again, and passes the verified snapshot as a private anonymous regular file: `bay enroll --recipe /proc/self/fd/3 --repo URL BAY_ID`. Bay's enrollment accepts a new ID only; a concurrent or existing registration cannot be overwritten. Registry errors, missing runtime disks, digest mismatch, unavailable images and failed opens **do not trigger enrollment**. Use `session-map unbind ENTRY` to revoke local approval or `session-map recipe --clear ENTRY` to remove the metadata and approval. Retargeting to a different Bay ID or kind also clears both.

## Bay status and routing

The picker calls `bay list --json` only if the map includes a Bay target, on listing, TUI start, or manual refresh. It consumes an array with `id` and `phase`. An absent project is `recipe-only (fresh)` if it has pinned recipe metadata, otherwise `not enrolled`. A missing executable, timeout, or malformed/failed list is `unavailable`, not `stopped`. For registered map targets the picker also requests one `bay doctor` inventory; verified missing disks are labeled `missing disk (registered)`, never recipe-only. Without a disk inventory the phase is only **what the registry reports**, not independent proof that the disk exists. Ordinary Enter / `open` always invokes `bay open --id PROJECT` even if the last status read was unavailable. A failure never falls back to local execution or a fresh clone. Set `SESSION_MAP_BAY=/absolute/path/to/bay` to override the executable resolved on your trusted host `PATH`.

For focused checks run `go test ./internal/sessionmap` from `bay/`. The tests use fresh map/state directories and Linux PTYs; local handoff runs a real program. The Bay CLI contract test records the exact list/open call without creating a VM. Terminal implementation references: [termios(3)](https://man7.org/linux/man-pages/man3/termios.3.html) and [xterm control sequences](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html). No third-party terminal library or Herdr plugin is linked.
