# Can an ordinary OMP installation run under a process barrier?

**Yes for the measured operations; not a production launcher.** On this Linux desktop all three launchers ran OMP and a nested OMP worker, confined the synthetic file operations and allowed the child commands to allocate and release memory. Two also mediated the requested Internet traffic. The process boundary shares the host kernel. The [accepted plan](../../PLAN.md#engineering-decisions-and-verification-gates) is to build an independent Bay provider, using all three trials as references. None is the selected production launcher or a universal default. No barrier switch landed in `bay`.

## Measured comparison

One pair of concurrent sessions per engine, in sequence. Each top-level OMP ran an explicit startup extension. It launched a Python command that started another real `omp --agent-name worker` under the inherited policy. The nested OMP executed the same checks without further recursion. We measured overlap of the two main probes using the host monotonic clock. We did **not** invoke a model, task scheduler, native task-tool delegation, interactive editor, remote MCP or existing session. `--offline` is not a firewall. A synthetic provider entry was present only to let RPC startup complete; no prompt was sent. [Harness](../../tests/e2e/process_barriers.py) · [Sanitized observations](../../tests/e2e/process-barriers-receipt.json).

| Linux engine | Synthetic host canary unchanged, fake secret unreadable, work + temp writable | HTTPS example.com / example.org | Two wall times (s) | Invalid launch |
|---|---|---|---|---|
| Direct Bubblewrap + libseccomp | 4/4 | Neither resolved; offline only | 1.088 / 1.090 | Missing required bind refused twice |
| Anthropic SRT | 4/4 | 200 via proxy / CONNECT 403 | 1.694 / 1.691 | Missing settings file refused twice |
| Codex sandbox CLI | 4/4 | 200 via proxy / CONNECT 403 | 1.476 / 1.560 | Missing named profile refused twice |

Every invalid launch exited 1 without the marker command taking effect. These are **specific** refusal checks, not proof that every missing dependency fails closed. An additional missing-executable check exercises the lab prerequisite gate. The host independently checked the canary contents after each run. Only a disposable file was used for write/delete. The measurement is one complete main + worker command per side, including curl and shutdown, not just startup. Direct didn't perform successful Internet requests, so these are not a speed ranking.

Each of 12 child commands touched 32 MiB in a mapping and closed it. Its own RSS grew by about 32 MiB, then returned within 4 KiB of starting RSS while still running. This is **not** OMP's heap, per-session cost, a guarantee about ordinary allocators or a disk reclamation test. All sessions shared one test scope (4 GiB aggregate, no swap, 512 tasks); the launcher set no per-session RAM, CPU or disk quotas. No physical memory was provisioned per sandbox. `/tmp` was tmpfs. Do not infer Btrfs behavior, Rust build capacity or a fleet size from these numbers.

## What changed during qualification

- [Bubblewrap](https://github.com/containers/bubblewrap#sandbox-security) starts from a minimal mount view. The measured build required explicit user namespace creation with `--disable-userns`. The lab supplies private writable roots, read-only `/usr`, an isolated network and a small libseccomp filter. **No Landlock layer and no domain proxy** in this variant. Two DNS failures aren't evidence of selective filtering. Excellent offline control; a production implementation needs a reviewed policy, IPC model and egress adapter.
- [SRT](https://github.com/anthropic-experimental/sandbox-runtime#configuration) brings a proxy and process-tree handling, but reads are broadly allowed unless restricted. Its default child `TMPDIR` differed from our isolated temp path; pass the private path to the child explicitly. In the first layout the host canary survived but writes at the same pathname in the hidden directory appeared successful inside the sandbox. That's not proof the host file changed. The final layout checks **separate rights**: an explicitly write-denied original directory and a hidden private subdirectory. Do not infer universal read isolation or a private `/tmp` from this configuration. Prefer an allowlisted filesystem view over enumerating sensitive paths.
- [Codex sandbox](https://learn.chatgpt.com/codex/agent-approvals-security) can launch OMP without using Codex for inference. The installed CLI uses `codex sandbox -P lab -- COMMAND`, not the `linux` subcommand shown in some documentation. Its executable must be visible during sandbox startup, so the test stages a private read-only copy, not a host home mount. Use a minimal named read profile and explicitly enable the [network proxy](https://learn.chatgpt.com/codex/config-reference); network-enabled alone is not domain mediation. Pin the supported interface and verify it with the actual distribution. This trial did not grant ordinary Codex workspace-write defaults.

**Pilot lessons:** use Codex's named profile and SRT's proxy behavior as two independent references for balanced access. Keep the direct Bubblewrap fixture as an offline comparison. Compare policy coverage, startup dependencies, update burden and everyday cost before qualifying *any* of them. Don't package these lab profiles as safe defaults. In particular, SRT's negative read list only covers named test paths, and neither a real vault nor unrestricted host programs were used as fixtures.

## Repeat on an isolated Linux test account

Linux x86-64 with user namespaces permitted by the existing OS policy, Python 3.11+, systemd user scopes, `bwrap` 0.13.1, libseccomp 2.6.2, `socat`, `rg`, curl, CA roots and a compatible `/usr` layout. The direct fixture uses this host's `/bin`, `/lib` and `/lib64` symlink layout. Node 22.22.0 and npm were staged from a checksum-verified official archive; use a trusted equivalent. Provide reviewed Linux **standalone binaries** of OMP 19.6.1 and Codex 0.174.0, not shell wrappers. Use a quiet desktop with no personal data in the test account. No root, user namespace policy change, shared login, sandbox opt-out or API key. The test sends plain HTTPS GETs for the two public example domains, never project data. Network, DNS or endpoint failure is not an allow pass.

```sh
set -eu
umask 077
lab=$(mktemp -d /tmp/bay-lab.XXXXXXXX)
node=$(command -v node)
omp=$(command -v omp)
codex=$(command -v codex)
# Use the trusted Node distribution's npm; no postinstall scripts or inherited npm credentials.
(cd "$lab" && env -i HOME="$lab" PATH="$(dirname "$node"):/usr/bin:/bin" \
  npm install --ignore-scripts --no-audit --no-fund @anthropic-ai/sandbox-runtime@0.0.83)
systemd-run --user --scope --quiet -p MemoryMax=4G -p MemorySwapMax=0 \
  -p TasksMax=512 -p CPUWeight=25 -- env -i PATH=/usr/bin:/bin HOME="$lab" \
  python3 -IB tests/e2e/process_barriers.py --node "$node" --srt "$lab/node_modules/.bin/srt" \
  --codex "$codex" --omp "$omp" >"$lab/results.jsonl"
```

Inspect the six rows and exit code; preserve sanitized results, then retire only the newly created test directory. The test creates and removes separate scratch trees and refuses missing executable arguments. No general-purpose launch argument. The lab uses fixed workloads and bounded command timeouts; its pre-pair headroom checks are **not** the continuous fleet watchdog. Do not increase concurrency or run arbitrary projects with it. Reconfirm transitive dependency versions against the receipt before comparing results.

## Requirements before ordinary use

1. Start a trusted launcher before executing any agent, startup plugin, shell or hook. Validate the OS, executable pins, profile, proxy health and every requested control. Refuse missing enforcement or unsupported policy; no unconfined retry. Select only explicitly authorized tool/runtime files, one project's writable root, isolated state and private temporary storage. Exclude host homes, vault, unrelated projects, sockets, inherited descriptors and environment credentials. Enforce the policy for descendants, including locally spawned MCPs. Treat pre-existing services as external capabilities.
2. Qualify `off`, `restricted` (explicit endpoints), personal `balanced` (reviewed service groups and grants) and opt-in public `open` separately. Public Internet is not local service access. Verify that approved tooling can use the authorized routes; domain permissions are neither identity nor assurance that data won't leave. Invalidate grants on shutdown and demonstrate safe behavior when a required service disappears.
3. Repeat synthetic canaries with ordinary file tools, native delegated tasks, real PTYs, agent hooks and local MCP processes. Exercise invalid policy and missing runtime prerequisites without changing global installation. Require private temp and sibling separation, actual Git saves, same-session cold reopen, reviewed restoration in Original and Copy and no lingering children.
4. Measure native control versus each eligible engine on identical disposable Rust trees: cold/warm time to usable prompt, file watching, compile, Git, scoped memory including helpers, allocated blocks, deleted-but-open files, snapshots retained, and desktop responsiveness. Report sample counts and spread, not projected capacity. Benchmark controlled inputs before considering heavier loads. No elevated fallback, per-session VM sizing or paid inference required.
