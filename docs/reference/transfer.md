# Cold backup, fork, and move

Use **export** to make a backup while retaining the original writer. Restoring a backup creates an explicitly named **independent fork**, not another owner of the source ID. Use **move** when the destination must take over that ID. Neither command captures RAM or a live terminal. Run `bay stop ID` first so Bay can quiesce guest state, record the conversation, and stop the VM. A live, missing, failed, or partially initialized disk is not a backup source.

If a previous network/disk replacement was interrupted, run `bay repair ID` before exporting or moving. Bay refuses to select between ambiguous cold disks.

## Key and storage

Generate one **32-byte random binary key**, not a password, a hex string, or text with a newline. Keep it separately from archives, outside the guest and outside directories available to unrestricted agents. For example, in a trusted private directory:

```sh
(umask 077; set -C; head -c 32 /dev/urandom > bay-transfer.key)
```

Both endpoints require the same key in an operator-owned regular file without group/other permissions. Do not put its contents on the command line. Move the key through a separate authenticated channel. Losing the key loses access to the backup. Anyone with it can read **and produce** archives: only import material from an operator you trust to supply executable guest images, disks, and profiles.

Outputs are new regular files, mode 0600, never stdout. Choose a trusted output directory on a local filesystem supporting hard links and file/directory `fsync`. Existing names (including symlinks) are not replaced. Use encrypted local storage if recovery of deleted files is a concern: native snapshots and authenticated import staging are plaintext within the private registry during processing.

## Back up and test a fork

To check a copy **without a working VM host**, run `bay verify --key KEY ARCHIVE`. It reads the entire encrypted stream, authenticates its end, checks every declared object against the bytes received, and prints the project IDs, backup/move kind and (for moves) destination owner as JSON. It does not open or create `BAY_HOME`, stage plaintext files, boot KVM, or require microsandbox. A wrong key, corrupt archive or incomplete copy is an error, with no success inventory. Successful verification is not a boot test: perform an independent restore before discarding the source.

```sh
bay stop research
bay export --key /secure/bay-transfer.key --out /backups/research.bay research
# On an independently configured destination, or in the original registry:
bay import --key /secure/bay-transfer.key --fork research-recovered /backups/research.bay
bay open --id research-recovered
```

A fork gets a fresh ID, generation 1, a new private runtime name and **off** networking. Both projects may later diverge. This is a full copy of private work, **not** the scrubbed-input worker workflow. A backup cannot be imported under its original ID even on an empty machine.

For an entire project library, stop every active non-worker project first:

```sh
bay export --all --key /secure/bay-transfer.key --out /backups/library.bay
bay import --key /secure/bay-transfer.key --fork-prefix recovered- /backups/library.bay
```

`--all` selects enrolled non-worker projects, excluding retired tombstones. It holds their lifecycle locks in sorted order and includes each shared base image and applied profile once. It does not export unrelated caches, unpublished profiles, Session Maps, workers, or administrative configuration. The prefix is concatenated literally; every result must be a new valid Bay ID. All target collisions and native dependencies are checked before the first registration. Each disk is committed separately. If a later member fails, rerun the same import: already committed members are not changed.

If you use Session Map, copy its portable map separately. A move keeps the original Bay ID. For a library fork, [generate a separate picker tree for the recovered IDs](https://github.com/shahzadlone/session-map/blob/main/docs/reference.md#open-a-restored-library-without-retargeting-every-entry) using the `bay verify` inventory and the same `--fork-prefix`. You do not need to re-create the folder hierarchy or edit 50 routes. Host command approvals are not restored.

## Rehearse losing the source laptop

The following drill uses **only synthetic projects**, not a backup of your real machine. It checks whether an independently stored archive is sufficient, not just whether a running source VM can be reopened. The source and destination commands run as separate processes and can run on separate compatible Linux/KVM hosts. Use a short, private run root on a protected filesystem on each one. No SSH credentials, cloud service, model download or personal Herdr session is needed at restore time.

1. On the source, build `bin/bay` and the OMP acceptance image and prepare the [daypilot fixtures](../acceptance.md). From the Bay checkout:

   ```sh
   umask 077
   export BAY_E2E_RUN_ROOT=$(mktemp -d "$HOME/bq.XXXXXXXX")
   mkdir -m 700 "$BAY_E2E_RUN_ROOT/keys"
   key="$BAY_E2E_RUN_ROOT/keys/recovery.key"
   BAY_HOME="$BAY_E2E_RUN_ROOT/operator" bin/bay keygen "$key"
   python3 -B tests/e2e/run.py daypilot --session-map /absolute/path/to/session-map \
     --recovery-out "$BAY_E2E_RUN_ROOT/portable" --recovery-key "$key"
   ```

   If you already have two synthetic native OMP packs, the [offline `onboard` source protocol](../acceptance.md#taking-an-existing-host-session-into-bay) produces the same kit without running an inference server. This was the source used for the measured independent restore.

2. Retain `portable/project.bay`, `portable/map.json` and `portable/expected.json` independently of the source registry. The last file records synthetic IDs and digests only; keep a trusted copy for comparison, not just one next to the archive on untrusted media. Deliver the **key separately**. On the destination, install the same verified host CLI build, pinned `msb` and firmware and this verification script with its sibling Python modules. Do not copy a registry, guest image, model, source fixture, Herdr session, or dotfiles.
3. With the source disconnected, run from the destination checkout (`KIT`, `KEY` and `BAY_MSB` are absolute paths):

   ```sh
   umask 077
   export BAY_E2E_RUN_ROOT=$(mktemp -d "$HOME/bq.XXXXXXXX")
   python3 -B tests/e2e/recovery.py "$KIT" --key "$KEY" --msb "$BAY_MSB" \
     --session-map /absolute/path/to/session-map
   ```

   The drill verifies the archive before the destination registry exists, imports a **fork**, checks it is stopped/off with no grants or host bindings, compares Git/index/untracked work, private settings, tool versions and exact bytes of both native histories and their attachment blob, then binds a new empty folder. With `--session-map`, it also regenerates the tree from the inventory and checks the original entry now points to the stopped fork. Bare `bay` from the new folder must attach a PTY to the right OMP conversation and cwd, not the newer competitor. Nothing calls a model or republishes Git data on the destination. The final census must show the guest stopped. Record which physical devices ran which half yourself: two fresh roots on the same laptop do **not** prove a hardware migration.

## Move one writer

1. Initialize the **actual destination registry** with `bay owner` there. Send the resulting 32-character public owner ID back to the source. Confirm both the owner ID and that the target project ID is unused; tombstones and previous handoff receipts also reserve names.
2. On the source, with `DEST_OWNER` set to that value:

   ```sh
   bay stop research
   bay move --to "$DEST_OWNER" --key /secure/bay-transfer.key --out /backups/handoff.bay research
   ```

3. Copy the ciphertext byte-for-byte. On the destination:

   ```sh
   bay import --key /secure/bay-transfer.key /backups/handoff.bay
   bay status research
   # Start only when ready:
   bay open --id research
   ```

A move binds **one ID and successor generation** to one destination registry. Before writing an importable ownership manifest or authenticated terminator, Bay durably retires the source. The destination accepts the matching owner only, at the original ID with the handoff generation. No source disk is deleted. The old Bay cannot reopen or retarget the retired project. A move cannot be imported as a fork. Established registrations and completed handoffs are not overwritten or replayed.

If output publication fails **after retirement**, do not clear the tombstone. If the output is present it may already be usable. Otherwise repeat `move` with the **same** ID and destination, choosing an unused output name. This reads the retained cold disk without reactivating it. If destination import is interrupted, keep the exact archive and repeat the same `import`. A private receipt binds recovery to the verified manifest and reserved native disk. While the project is `importing`, ordinary opens are refused. An incomplete native boot can be stopped and discarded on retry; an already verified stopped disk can finish its registry commit without booting again. Never remove an owner marker, project record or receipt to force a retry.

On a partial library retry, Bay checks verified disks before restoring another member. A completed project intentionally opened through Bay may remain running; its VM must match the project's current running or stopped state. A verified disk still awaiting its registry commit must be stopped. If a verified VM is missing, disagrees with its record, or cannot be inspected, the retry refuses to proceed rather than stopping or recreating it.

This is an **operator-coordinated offline handoff**, not a distributed lock service or protection against hostile administrators. Do not clone/roll back a registry and its owner marker, run the retained guest directly with `msb`, or give an agent administrative access to the registry, keys, or snapshots.

## What travels

The encrypted manifest inventories every object by type, byte count and SHA-256. It records the disk format and architecture, each project's managed root disk capacity, memory and CPU allocation, exact base-image archive digest, applied profile digest, enrolled revision and public remote (if present), guest cwd, entry argv/kind and recorded conversation ID. The native cold disk carries the private home, checkout including uncommitted work, transcripts, attachment blobs, and local overrides that actually exist on that disk. A missing image or profile is an error; import never fetches a replacement. The restored profile is pinned to the applied bytes. A differing previous profile selection is reported, not activated.

Disk capacity stays with the project: one library can contain 2, 4, and 8 GiB disks. Older archives without a per-project capacity restore at 2 GiB. Export and import check each native snapshot against the project's declared capacity, including before source retirement. Transfer does not resize disks.

For native OMP and Pi sessions, the manifest also preserves each remembered session UUID and its guest working directory. Switching adapters does not replace the other adapter's session selection on restore. The transcripts themselves stay on the encrypted guest disk, not in profile bundles. Older archives without per-adapter history retain the active selection they actually recorded.

Bay does not serialize host folder bindings, runtime names, host environment, broker policy, credentials, or capability grants. A disk or explicitly configured argv can still contain sensitive material; this is not a sanitizer. Restore selects a new runtime name and only `--no-net`, not any source network mode, host mount, service, or socket. With [microsandbox v0.8.4](https://github.com/superradcompany/microsandbox/releases/tag/v0.8.4), `create --from-snapshot` creates **and boots** a VM. Bay validates the native descriptor, layer/base requirements and allowed resources first, boots offline with `--pull never`, stops it, and only publishes a stopped registration. Guest processes and harnesses are not automatically resumed on import.

The v1 stream uses Go's HKDF-SHA256 with a fresh random 256-bit archive salt and AES-256-GCM with consecutive frame nonces. Every frame length and payload is authenticated, including a mandatory final empty frame; trailing bytes, truncation and reordered frames fail. Data is streamed, not buffered as a whole VM. Archive objects have no extraction path: import assigns its own private staging names, checks the full stream and manifest, and installs content only at digest-derived destinations. Limits include 256 projects, 768 data objects, 1 MiB of manifest, 32 GiB per image, 8 GiB per compressed native snapshot, 8 MiB per profile and 256 GiB aggregate plaintext. The snapshot cap limits the transported bytes, not guest disk capacity; it does not grow for larger disks. Nested native formats have their own integrity, decompression, and resource checks. Allow disk space for staged objects **and** native verification and restore.
