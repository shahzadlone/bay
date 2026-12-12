# Local release check (Linux x86-64)

From a trusted Bay Git checkout, run:

```sh
make release-check
```

Use an ordinary user, an executable temporary filesystem with free space, GNU Make and coreutils, a native Go toolchain satisfying `go.mod`, a C compiler (`cc`) and libc development files for the race detector, binutils (`readelf`), Python 3.11+, `/usr/bin/git` with its HTTP backend, and `/usr/bin/zstd`. Tests use loopback and Unix sockets. The Makefile prefers `.build/toolchain/go/bin/go`; use `make release-check GO=/absolute/path/to/go` to select another installed toolchain. Otherwise the required system commands must be in `/usr/bin` or `/bin`. A missing tool or failed race test fails the gate; nothing is installed or downloaded.

`TMPDIR`, if provided, must exist and allow private, executable temporary files. The script creates a private child for `HOME`, all writable XDG roots, the registry, `TMPDIR` and `GOTMPDIR`. It does not inherit runtime-test opt-ins, host credentials, a Herdr session or the user's Go and Git configuration. Go uses the checkout's `.build/gocache`, with toolchain switching and module downloads disabled. The checkout, tools and cache must be trusted; this is isolation from personal state, not a sandbox against malicious source code.

## What counts as a pass

1. Build `bay` and `bay-guest` once with `make build` for `linux/amd64` (`GOAMD64=v1`, CGO disabled, trimmed paths, no VCS stamp or build ID). Reject a binary with a dynamic loader or dynamic segment. The guest flags match the offline image recipe; this does **not** build or verify a guest image.
2. Run `make check` (vet), `make test` without cached test results, and discover Python `test_*.py` unit tests under `tests/e2e`. Discovery does **not** run the real-guest e2e driver.
3. Run race-enabled tests for the registry, profiles, policy broker, transfer and checkpoint/worker packages. The transfer suite's `TestVerifyWithoutRegistry` checks a synthetic backup's authenticated inventory and rejects a wrong key, truncated ending, trailing bytes and a bad digest without returning a success summary. Recovery tests also exercise interrupted imports and fenced moves with a synthetic disk driver, not KVM.
4. Use the **built host CLI** to initialize an empty registry, confirm that a separate `bay owner` invocation recovers the same identity, and confirm `bay list` is empty.

Only exit status zero is a pass. The final line names a new private `.build/release-check.XXXXXXXX/` directory containing both binaries, `SHA256SUMS` (run `sha256sum -c SHA256SUMS` **inside** that directory) and `identity.txt`: Git revision and dirty flag, Go executable digest, versions and per-binary Go build settings. Build from a clean, unchanged checkout with the same toolchain when comparing digests. A commit ID alone does not identify a dirty build, and a checksum is not a signature. No prior `bin/` is overwritten. Temporary registry and test files are removed on normal exit; discard the retained directory when no longer needed.

## Separate manual readiness gates — not run here

| Gate | Evidence to require before making the claim |
| --- | --- |
| Two physical machines, two owners | On independently initialized, compatible KVM hosts, use synthetic data and a destination-bound move. Prove the old owner cannot restart the source, the intended owner alone can import, and the destination starts stopped, network off, with no inherited grants. Cold-open and check the exact session, attachment, cwd and work. Two registries on one machine do not count. |
| Full 25 resident and tasked | Follow the [guarded acceptance protocol](acceptance.md) without changing thresholds. Require an overlapping census of 25 distinct live guests/OMPs, then a distinct persisted reply for each while the cohort remains live, plus final stopped census. Report pressure stops and achieved cohort size; distinguish serialized tasks from simultaneous generation. Cold/handoff waves require their own evidence. |
| Storage and independent backup | Budget real space for growing disks, images, staging and restores. Put an encrypted backup on independent media with the recovery key independently recoverable. With source storage unavailable, verify and restore into a new registry and inspect staged, dirty and ignored files, native history and attachments. A local checkpoint, Git push or `bay verify` alone is not a restore. See [backup and restore](reference/transfer.md). |
| Permission isolation | Under the planned OS identities and actual guest policy, prove an untrusted account/guest cannot read operator state or keys, reach privileged sockets or cross project boundaries. Test denied network access and explicit grants with synthetic canaries. A private directory or second `HOME` does not isolate processes of the same UID. See [operator boundaries](operator-boundaries.md). |

A skipped opt-in test, a safely stopped trial, and a successful software gate are three different results. None establishes hardware capacity, off-machine recoverability, or permission isolation.

### Observed release-candidate checks

The local gate passed with Go 1.27.5 on Linux x86-64, including nine Python tests and race-enabled transfer tests for partially completed library imports. The candidate `bay verify` authenticated the **384,683,968-byte** [real-guest synthetic archive](../tests/e2e/recovery-receipts.json), reported its one expected project with no registry present, and refused a wrong key and a truncated input without printing a project inventory. `bay capacity` read one of the 25 stopped projects without changing its manifest.

A separate fresh-restore attempt **did not run**: its physical-host admission gate refused during baseline at 2.89% full memory pressure with 22,626 MiB available, before export, import or a guest boot. The successful earlier same-machine restore remains evidence for its recorded build. Neither authenticating that archive nor passing software tests qualifies this release candidate for 25 live projects or disaster recovery on a second physical machine.
