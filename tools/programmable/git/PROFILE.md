# `bay-git-profile` — Linux Git transfer lab

Standalone, experimental `bay.bwf.git.lab.1`, **not** a stable BWF version or a general backup. Use small disposable, quiescent fixtures with private, trusted parent directories and case-sensitive Linux filesystems. Requires Git plumbing as provided by `/usr/bin/git` 2.56.1, `openat2` and no-replace rename. No network, live accounts, installation, execution of project code, ref publication or Apply.

```sh
pin=$(bay-git-profile capture repository SOURCE history.json \
  --ref refs/heads/side --ref refs/tags/v1) || exit 1
bay-git-profile inspect history.json "$pin" NEW_CLEAN
bay-git-profile restore history.json "$pin" NEW_CLEAN \
  --max-checkout-bytes 16777216 --max-checkout-entries 4096

pin=$(bay-git-profile capture workspace SOURCE dirty.json \
  --ref refs/heads/side --ref refs/tags/v1 \
  --untracked sub/u --ignored ignored) || exit 1
bay-git-profile inspect dirty.json "$pin" NEW_DIRTY
bay-git-profile restore dirty.json "$pin" NEW_DIRTY
```

- **Capture** always includes the symbolic HEAD branch. Repeat `--ref` for additional full UTF-8 local branch or tag names, never globs. Repository includes exactly the Git objects reachable from those tips. Restore builds a clean index and writes HEAD's blobs and links directly, with Git executable modes, without checkout filters. Workspace adds the stage-zero index, index-only blobs and separate working bytes, regular permission bits, links and deletions. Extra paths require explicit `--untracked PATH` or `--ignored PATH` for each existing file or link; arguments are literal raw paths relative to SOURCE. Matching `.gitignore` rules must be recoverable. Nothing selects all extras. The output is a new file outside SOURCE.
- **Review** the entire inventory before transfer: old blobs, authors and tag metadata travel too. The JSON contains plaintext in hex, **not encryption**. Keep the 64-character lowercase SHA-256 of all file bytes separately; use an independently trusted channel. The pin checks bytes, not origin, authorization or the destination. Inspect and restore take the same pin and an explicit **absent** destination. Both read the inventory once, check the pin before parsing, reconstruct only from those bytes, validate Git identity, closure, paths, modes and index, and run strict Git integrity checks. Inspect uses temporary Git storage and ignore files in the destination parent, not a full checkout. It prints JSON with destination bytes in hex, profile, revision, refs, inventory size, object IDs/types/sizes/digests and index-only flags, selected working states, exclusions and missing Git objects. Missing required objects fail the command. No application dependency assessment.
- **Restore** stages a private new repository in the destination parent and publishes by no-replace rename. Even an existing empty directory is refused. No source repository is needed. Git runs in fresh repositories with empty templates and isolated config, no hooks, remote protocols or lazy fetch. No source Git configuration, hooks, reflogs, unselected refs, unreachable objects, host credentials or grants are copied as administrative state. Explicit file and history selection is **not redaction**.

Use a trusted, private, stationary destination parent and a quiescent
source. Capture flushes the inventory and Restore flushes the reconstructed
files, Git metadata and directories before publication. Both sync the
destination and staging directories after rename. Bay checks the destination
parent and staged output identities before rename and checks the published
path after sync. If the path changed after publication, keep the source
and locate the original directory before trusting any output. If Bay reports
**destination published but directory sync failed**, keep the source and
inspect the existing output. Do not assume the name survived a crash or
retry over it. No concurrent-writer, automatic crash recovery or physical
power-loss guarantee.

Capture and Compare require Linux inotify. They watch the source root,
Git administrative directories used for refs and objects, and existing
parents of selected Workspace files (up to 8192 watched directories).
An observed edit, even if reverted, or a queue overflow blocks publication
or a match report. An unrelated edit in a watched directory can also
invalidate a check. Stop writers first: watches start progressively and
end just before publication or output. They are not an atomic snapshot
and cannot cover every write mechanism, such as memory-mapped writes.

Use a destination ending in its actual new name (`./copy`, not
`copy/` or `copy/.`). Capture, inspect and restore reject ambiguous
endings rather than silently using a shortened path. If capture reports
**inventory published but pin output failed**, preserve the existing
inventory. Review it on the trusted source host and compute its pin with
`sha256sum < inventory.json` before sharing. A digest measured after an
untrusted transfer does not establish the original bytes.

### Comparing after a lost restore reply

```sh
bay-git-profile compare dirty.json "$pin" EXISTING_CHECKOUT
bay-git-profile compare dirty.json "$pin" EXISTING_CHECKOUT --restored
```

Use the original independently held pin. Compare validates the inventory
and reconstructs the same selection from the existing checkout in private
temporary storage beside it. Keep the checkout still and its parent
writable. The original source is unnecessary. A mismatch or incomplete
check exits nonzero, without overwriting the checkout or offering a new pin.

`matches_selection: true` covers symbolic HEAD, selected refs and their
reachable objects. By default only Workspace compares the index and selected work
(including deletions, modes, links and explicitly selected extras).
Repository reports `working_state_compared: false` even on a dirty checkout.
The default comparison ignores unselected files.

Add `--restored` immediately after recovery to also check the checkout
Restore should have produced. Repository requires the HEAD index, exact
blob bytes, 0644/0755 file modes and link targets. Workspace requires the
saved index and working state, not a clean HEAD. Both refuse extra files,
links and empty directories outside `.git`, even ignored ones. The check
lists expected parent directories via `/proc/self/fd` without opening
extra files. `restored_files` counts present files and links, not
directories or deleted paths. `restored_refs` counts the exact selected
branch and tag set. Strict comparison checks loose and packed names,
including namespaces outside the selection. Extra branches, remote refs,
a stash and conflicting packed tips block a match. Empty directories
left by ref deletion do not add a ref. Use ordinary Compare if you
deliberately added refs afterwards.
Restore sets the checkout root and working directories to **0700**;
it doesn't copy the source's directory permissions. Strict comparison
checks that mode even on an empty checkout. Ordinary Compare ignores
directory permissions. Neither mode verifies timestamps, reflogs, peeled
tag caches or all Git administrative data, proves an earlier Restore ran,
or proves the current branch was pushed.

### Reviewing pending Git changes offline

`inspect` reports `pending.staged_hex` (HEAD versus index) and
`pending.unstaged_hex` (index versus tracked working files) from the
verified Workspace inventory. Paths are hex-encoded bytes. A path can
appear in both lists. `staged_total` counts all staged paths. When
`staged_truncated` is true, only the first 8192 appear; review the full
index against HEAD before relying on the list. Renames count as deletion
and addition. Working
changes compare raw contents, file versus link, and the Git owner
executable bit, not checkout filters, timestamps or other permissions.
Selected untracked and ignored paths remain separate under `work`.
Repository reports `pending: null`, not a claim that the source was clean.

### Estimating restored size

Compare `inventory_bytes` (transfer file) with `checkout_bytes` (expanded
file contents and link targets). A Repository counts the HEAD blob at
**each** path, even when several share one object. A Workspace counts only
the selected working bytes, not deleted files or index-only content.
`restore --max-checkout-bytes N` refuses a larger checkout before writing
working files; equality is allowed. Zero allows empty content. Without the
option there is no additional checkout byte limit.

`checkout_entries` counts files (including empty ones), links and each
required parent directory once, excluding the destination root and `.git`.
Deleted paths need no entry or parent. Use `--max-checkout-entries N` alone
or with the byte limit. Both ceilings are inclusive; zero entries allows
an empty working tree only. Neither limit changes the inventory or its pin.

This is not a disk-space reservation. Budget separately for Git objects,
index, directories, allocation overhead and private verification storage:
Git reconstruction and integrity checks still run before the size decision.

### Filesystem metadata

Workspace capture and comparison refuse visible extended attributes
(including POSIX ACLs) on the checkout root, selected working paths and
their existing parents. Unselected extras are not inspected. Repository
capture ignores working files; `compare --restored` checks them. Restore
also checks the new working tree before publication, so inherited
attributes can block restoration on the destination filesystem. Bay
does not strip attributes, transport their values or verify metadata
under `.git`. Use a filesystem that supports listing extended attributes.

## Fixed interoperability vectors

Run `cargo test --locked --test profile` here with Python 3 and Git on Linux.
The [Python reader](tests/vectors.py) independently builds the expected Git
objects and canonical inventory using only the standard library. It accepts
**only these four fixtures**, not general transfers. The [Rust tests](tests/profile.rs)
create the source with Git, capture both inventories, remove the source,
check exact bytes with the second reader, restore with Rust and compare the
index and working file. Python rejects a trailing LF by exact comparison.
Rust rejects it even when given the recomputed pin.

`main` contains one file (`6e6f74652dff` in hex), mode `100644`, bytes
`base\n`, with an annotated tag `v1`. The Workspace vector adds a staged
executable blob (`00ff7374616765`) and separate working bytes (`00ff776f726b`,
mode `0640`). Repository carries neither. Pins are SHA-256 of the whole
envelope regardless of Git object format.

| Git | Profile | Bytes | SHA-256 |
|---|---|---:|---|
| SHA-1 | Repository | 1189 | `f749cd59b4ce9a99ec345cd4284c99d8c44d602de440d6ffd069ac5fa90db3e6` |
| SHA-1 | Workspace | 1463 | `431076ba8e7959265a2c69c8b3a6966f8a5c03464f2b6b7751b88e56227dda94` |
| SHA-256 | Repository | 1455 | `d4da92bb6cc26c2821b07e722a68b3070d0498b08ab43bc316cc8a2d9af0be8d` |
| SHA-256 | Workspace | 1777 | `c87629c0c2f7cf5e9bad9166eeb0f5d54441f8ce3ec5135221ba23dc653b387e` |

## Experimental inventory

Compact UTF-8 JSON in the field order below, as emitted by the pinned Rust serializer. Reject unknown, missing, duplicate, reordered or noncanonical fields and trailing bytes. All byte strings use lowercase hex. Maximum 32 MiB inventory and Git command output, 128 refs and 8,192 records in each of objects/index/work.

`version`, `profile` (`repository` or `workspace`), `format` (`sha1` or `sha256`), `head` (full branch name), `refs` (sorted name → Git ID), `objects` (sorted by ID: `oid`, `kind`, `data` raw Git object body), `index` (raw path order: `path`, `mode` Git mode string, `oid`), `work` (raw path order: `path`, `scope` tracked/untracked/ignored, `state`). State has `kind` deleted, file (`mode` decimal permission bits, `data`) or symlink (`target`). Repository leaves index and work empty. Workspace requires exactly one tracked state per index entry. Inspect historical bodies by decoding object `data`, including raw commit and tag headers; inspection summaries intentionally omit bodies.

Use ordinary complete local repositories with files-based refs, default Git mode and ignore semantics and a regular `.git` directory. No detached/unborn HEAD, shallow/alternate/promisor object storage, submodules, Git LFS pointers or payload transport, split/sparse/flagged or conflicted index, directory replacements, local ignore overrides, special files, hard-linked working files, absolute links or link targets containing `..` or `.git`. No ACLs, xattrs, ownership, timestamps, empty directories, filters, machine-local settings or other platform metadata. Do not select this profile if those are required. The source object store and Git metadata must be trusted, not adversarial inputs. The synthetic fixture tests compare parent order, tags, committed tree, index, status, staged and unstaged binary diffs, and independently enumerated path bytes, modes and bodies. Fixed-vector agreement is not a general independent implementation or a stable-wire claim.
