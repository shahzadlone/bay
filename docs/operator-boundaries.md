# Running Bay when other agents still run on the laptop

**This applies to every barrier.** Bay confines a workload, not every other program on the laptop. Check [daily agent readiness](acceptance.md#daily-agent-readiness) and the [staged adoption checklist](planning/daily-agent.md#d6-daily-use-decision-and-staged-adoption) before using valuable files. Use separate registries for the Rust preview and the Go release.

An unrestricted agent running under your login can still use your host permissions. That includes reading an unlocked vault, editing the original, replacing a user-writable `bay` or shell startup file, using the control socket, changing approvals and deleting local checkpoints. A separate `HOME`, private directory permissions, another `BAY_HOME`, a different Herdr session or a stronger guest barrier **does not separate processes with the same host UID**. Encryption at rest does not protect an unlocked registry or keys readable by that UID.

## Before opening a Rust Bay from Herdr

Prefer keeping your **trusted desktop and Herdr login as the operator**. Move any unrestricted agent work to a low-authority account in a separate session, or use separate machines. If the desktop itself is untrusted, use a trusted machine and terminal instead. A password prompt in the same account is not a substitute for this separation.

| Owner | What belongs there |
|---|---|
| Human operator | The private registry, host originals, approved profiles, managed keys, broker references and local policy. Keep a separately recoverable backup and its decryption material outside the reach of the working account. |
| Operator or trusted administrator | The verified Bay installation, dependency and helper binaries, startup files and executable search path. No writable parent or checkout controlled by an unconfined agent. |
| Operator's independent login session | The terminal, Herdr server, socket directory, client, shell, desktop session and user services. A second pane or changing users inside an untrusted terminal does not make the terminal trustworthy. |
| Separate low-authority login | Any unrestricted tools. Give them no access to the operator's projects, keys, session sockets, terminal, desktop or privileged groups. |

From the trusted terminal, [select the intended private Herdr server](reference/rust.md#actions-and-resources) or run Bay directly. The host shell and the new tab's `open` prompt are **outside** the barrier. Review the UUID, mode, entry and network before entering. Start agents only after entering Bay, or use the approved managed entry. If the launch fails, the tab exits or you detach, check which shell has focus before typing. Never retry an agent command at a host prompt. Stop and revoke from the trusted side; neither operation secures another process running under your login.

The registry owner value and generation prevent selecting the wrong registration. They are **not** passwords or proof of human presence. The launcher checks a private socket, same-UID server and recorded terminal identity. Herdr receives the executable and registry paths, Bay UUID, owner, generation and tab label, and controls the terminal. Do not forward its socket or share its session. An in-tab confirmation cannot protect against an untrusted terminal or server.

**Evidence boundary.** The [private Herdr rehearsal](../scripts/rust-herdr.py) exercised a disposable registry, private server, independent launch confirmation, cancellation, stale selection refusal, a shell in `/work/repo` and detach. It did not test mutually untrusted desktop accounts, authenticate a human, or isolate a hostile process running as the operator. The Rust preview has no independently protected service enforcing a second-factor start or policy lock. No installer provisions this account separation.

## Three practical operating modes

1. **All coding sessions confined, one trusted desktop operator.** Stop old host agents through their own sessions. Install verified `bay`/`msb` outside checked-out projects. Don't authorize local picker bindings for agents. Put one project per guest; no home, general SSH agent, Git credential helper, `docker.sock`, Herdr or systemd socket inside. Back up outside the host under a different identity. This is the mode exercised with disposable fixtures.
2. **One physical machine with mixed-trust users.** Use separate login accounts: one trusted human-controlled operator owns Bay state, artifacts, credentials, binary directory and picker config; a separate low-authority account runs any unconfined agents. Projects and vault live outside the low-authority account, with private parent directories. Use a separate login/terminal session to run Bay as the operator and the operator's Herdr instance. Grant access to `/dev/kvm` only as needed using your distro's ACL/group. Do not put the untrusted account in `sudo`, `wheel`, `docker`, or operator groups; do not share user buses, desktop sessions, terminals, `SSH_AUTH_SOCK`, service sockets, inherited FDs or passwordless sudo. A same-user cached authentication token or a GUI session that can inject input into the operator terminal can undo this separation. Account creation, access changes and moving real secrets intentionally are **not** automated here. Administrative separation is only useful if the rest of the OS setup enforces it.
3. **Separate owned machine.** Run Bay and Herdr on a host never used for unconfined agents. Access the human operator account from a trusted terminal using your normal secured login; don't forward the SSH agent or expose the management layer to guests. This also lets you place a heavier project on a larger machine. Transfer through `bay move` or an explicit backup fork; do not share a live registry over network storage. An ordinary backup duplicated onto a second machine cannot provide global exclusion by itself.

### Rehearse separate Linux accounts

Add `--accounts` to the [two-guest rehearsal](reference/rust.md#two-guest-network-drill)
using only disposable fixtures. Each Linux guest creates two unprivileged
UIDs, each with a private home and a separate registry under a common
administrator-owned parent. Both use the same Bay binary and workspace
name. Both must save and verify their own checkpoints. Even with the
operator's exact UUID and registry path, the other account must lack file
access and fail verification. During that check the operator has an
offline Process shell waiting for input after Ctrl-] detach. The other
UID must lack access to its socket path and delegated cgroup controls.
The operator reattaches to the waiting shell, supplies a fixed reply,
checks the resumed edit, detaches and stops. After verifying the original,
home canary and saved points, a fresh confined command reads both edits.

The test never creates accounts on the laptop. It exercises Linux
filesystem and socket-path permissions, not separate desktop sessions,
human presence, inherited handles or safety from programs running as the operator.

## Configure tools, not copies of your entire home

Stage the particular Vim config, shell/editor files and agent skills you want followers to receive in a private curated source root. If an existing dotfile is a symlink, select the reviewed regular file, not the host link. Reject secrets, histories, browsers, auth databases and PKI files from profile inputs. Even a harmless-looking rc file or skill can execute code **inside** the guest. Review its semantics as well as its bytes. For package changes build a **new image**; changing a profile isn't an OS package manager and rolling it back doesn't undo migrations made by a newer binary. Never accept a workspace-authored image/profile silently. A clean `enroll --recipe` is not a recovery of ignored work or conversation history.

## Practical recovery drill

For the Rust preview use [Recover without handing over permissions](reference/rust.md#recover-without-handing-over-permissions) and [independent OMP recovery](reference/rust.md#what-to-keep-for-an-independent-omp-recovery). The following guest commands refer to the **Go microVM release**.

Create a test Git commit, an uncommitted edit, a private ignored note, a synthetic attachment, a Vim mapping and a known native agent conversation under a disposable guest. Stop it. Export to independent storage under a key the guest never sees. Initialize an unrelated empty registry, import as a new fork or perform a destination-bound move, and confirm exact contents, conversation, cwd, `network:off`, and absent grants before enabling tools. Keep the original until the drill succeeds. Do not use this drill against real vault paths or decide from `git status` alone.

On failure or after a crash: `bay doctor` inventories *only the selected Bay runtime*. `bay status ID` shows physical state and manifest separately. A missing VM never means 'make a new one'. An interrupted policy change blocks reopening until `bay repair ID`; a failed import resumes via the **same verified archive and key**. Failure during stop can leave a running guest with its broker disabled: retry `bay stop ID`; do not kill unrelated runtime processes. Only use `bay destroy --confirm ID ID` for deliberate irreversible disk destruction; it does not rewrite backups or a remote. Profile conflicts are repaired in a guest recovery shell rather than by copying over the working tree.
