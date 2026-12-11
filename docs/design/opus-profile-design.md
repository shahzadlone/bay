# Bay + Session Map: Design Proposal

> **Independent Opus 5.5 proposal, preserved for comparison.** This is not a runbook. The [Bay build plan](bay-build-plan.md) adopted one-way reviewed profiles and private project state, but chose delivery **into** the guest rather than mounting host profile directories. Proxy-only access is not `off`; a cold disk restore at an unchanged guest cwd does not itself require unpacking a session. The [standalone Session Map](https://github.com/shahzadlone/session-map) is not a view over `bay ls` alone. See [Bay’s operator guide](../getting-started.md) and [acceptance report](../acceptance.md) for supported and tested behavior.

## Core decision: three layers, with one direction of trust

| Layer | Contents | Form | Mutability |
|---|---|---|---|
| **Image** (per digest) | OS, toolchains, vim/nvim binary, terminfo, pinned `omp`/`pi`/`codex`/`claude` CLIs, `bay-init` | Local OCI build from a `Containerfile` in a Bay repo, pinned by digest | Immutable. Upgrading means a new digest. |
| **Profile bundle** (per hash) | vimrc and **vendored** plugins, shell rc, terminal config, `~/.agent` skills, omp config without auth | Content-addressed tarball, mounted **read-only** at `/opt/bay/profile` | Immutable. Refreshing means a new hash. |
| **Project state** | Repo at `/work`, guest `$HOME` volume, harness session stores | Per-project disk | Mutable and private |

Nothing from the host home is mounted. The guest sees only three things: `/work` (that project), the profile bundle (read-only), and its own home volume.

**Fixed guest path:** `/work` is the same in every VM. omp JSONL (and likely Claude's cwd-keyed project dirs) bind the cwd. A constant path means host relocation never breaks a resume. `pack`/`unpack --cwd /work` is only needed when moving between machines.

## Personalization without per-file merge machinery

Don't build managed per-file sync in v1. It was untested and it is where the complexity lives.

- `bay-init` symlinks managed dotfiles from `/opt/bay/profile` into `$HOME` on each boot.
- Local customization goes in override hooks the bundle already sources: `~/.vimrc.local`, `~/.bashrc.local`, `~/.agent/skills.local/`. These live on the project home volume and are never touched by refresh.
- If a user replaces a managed symlink with a real file, `bay-init` leaves it alone and `bay doctor` reports drift. There is no auto-merge.

## Credentials: the guest never holds keys

Run a host-side **egress proxy** per VM. It enforces a domain allowlist and **injects** the API auth header. Harnesses point at it via `ANTHROPIC_BASE_URL`, OpenAI base URL config, and so on.

- No SSH keys enter the guest. Git push either goes through a host-side helper scoped to that repo's remote, or happens from the host.
- **Unproven:** subscription/OAuth login flows for claude and codex may not work through a header-injecting proxy. If they don't, the fallback is a per-project, revocable, low-scope token placed in the guest. Treat that token as readable by agents and document it as such.

## Opt-in sync from the main laptop

**Transport.** Profile sources live in a git repo on the laptop. The Bay host runs `bay profile pull` over SSH using the *host's* key. The pull:

1. Verifies SSH-signed commits.
2. Builds the bundle from an explicit **allowlist**, never by copying `$HOME`.
3. Rejects absolute paths, `..`, and symlinks that point outside the bundle.
4. Runs a secret scanner (gitleaks) plus a hard denylist: `.ssh`, `.gnupg`, `.netrc`, `*token*`, `gh/hosts.yml`, omp auth and session dirs, shell and vim history.
5. Stores the result as `profiles/<sha256>/`. The last N bundles are retained.

**Per-project policy** in `bay.toml`: `profile = "pinned:<hash>"` or `profile = "follow:stable"`.

**Semantics:**
- **Apply:** a new bundle takes effect only at VM start. Running VMs are never hot-mutated.
- **Rollback:** `bay profile pin <project> <prev-hash>`, then restart. This is byte-identical because bundles are immutable.
- **Rebase:** effectively free. Local overrides sit beside the bundle, not inside it. `bay doctor` shows real-file drift from managed paths.
- **Reverse direction:** guest-to-laptop sync never happens automatically. `bay profile export-diff` produces a patch the user reviews on the laptop.

## Upgrades and other edge cases

- **Guest upgrade:** snapshot the home volume first, then switch the image digest. Rollback restores the snapshot *and* the old digest, because harness state may have migrated forward. This path is untested and should be a required test before any upgrade feature ships.
- **Network strict-off:** untested. Default to strict with proxy-only egress. Strict-off is a per-project explicit flag that logs a warning.
- **Unix socket paths:** use `/run/bay/<8-char-id>/`, never project names, to stay under the 108-byte `sun_path` limit.
- **Empty cache:** `bay up` pre-pulls or builds the image by digest separately, as observed. Never rely on an implicit pull.
- **Skills containing scripts:** these execute only inside the guest. That is acceptable, because the guest is the trust boundary.
- **Concurrency:** cap live VMs at 25 via a host memory budget. Idle VMs are stopped LRU; the session pack is saved before stop.

## Portable restore

A project archive contains:
- the repo (git remote or bundle),
- `bay.toml` (image digest and profile hash),
- a home-volume tarball with harness caches excluded,
- `omp session pack` outputs.

Restore on a new host:
1. Build or pull the image by digest.
2. Pull the profile hash, or fail loudly if the laptop isn't reachable. Bundles should be included in the archive as an option.
3. Untar home.
4. Run `unpack --cwd /work`.

**Unproven:** the equivalent pack/restore path for claude, codex and pi sessions. Until it is tested, rely on the constant `/work` path and plain directory copy.

## Session Map picker

Keep it standalone and boring:
- `bay ls --json` reads `~/bay/projects/*/bay.toml` plus live state from microsandbox. No database is needed at 50 projects.
- v0 is `fzf` over that output, showing columns for project, state, harness and last activity. It then calls `bay attach <id> --harness {omp|pi|codex|claude|shell}` in a new Herdr pane.
- Replace fzf with a TUI only once fzf actually hurts.

## Minimum useful vertical slice (about 1–2 weeks)

1. `bay image build`: one Containerfile, digest-pinned.
2. `bay profile build` from local allowlist paths. Laptop pull comes later.
3. `bay up/attach/stop <project>` on microsandbox v0.8.4: `/work`, read-only profile mount, home volume, short socket path.
4. Egress proxy with key injection for one harness (omp).
5. fzf picker launching into Herdr.
6. `bay pack/restore` for one project.

**Deferred:** laptop sync, follow channels, upgrades with snapshots, the other four harnesses' proxy auth.

## Tests (automated, required for the slice)

**Isolation canaries:** plant random tokens in host `~`, the vault, `~/.ssh`, and a sibling project. From the guest, run `find / -xdev` plus a grep, `/proc` env scans, and attempts to reach host SSH and the metadata/LAN. All must find nothing.

**Key canary:** a fake API key configured on the proxy must never appear anywhere in guest-readable state, env or files.

**Bundle builder:** each of these fixtures must be rejected:
- a symlink-escape fixture,
- an `AWS_SECRET`-style fixture,
- a `.ssh` fixture.

**Pin and follow:** after a new bundle is published,
- a pinned project's bundle hash is unchanged,
- a follow project gets the new hash on restart,
- rollback restores the old hash exactly.

**Relocation and restore:**
- Move the project dir on the host; omp resume still works.
- Pack on host A, restore on host B with a different user and path; omp resume still works.

**Socket length:** a project with a 200-character name still boots.

**Cold start:** boot from an empty microsandbox cache.

**Soak:** 25 VMs, with 25 stop/resume cycles each, then check memory ceiling and leftover sockets.

## Explicitly not building

Live profile hot-reload, a bidirectional sync daemon, per-file three-way merge, a custom registry database, and paid or remote sandboxes. Each is unjustified until the slice reveals the need.
