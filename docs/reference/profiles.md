# Profiles

A profile discloses a small set of **reviewed text files** to every project enrolled in it. It is neither a home-directory mount nor a tool installer. Run publication on the trusted operator account, outside guests. A guest cannot request a host filename. No Git hooks, templates, shell expansion, file watching, URL fetching or package installation are part of `bay profile`.

The [planned workspace settings](../design/workspace-contract.md#absorbing-profile-and-file-updates) separate change detection from per-Bay approval. Today, following a published channel opts into that channel’s reviewed updates on cold open. Pin a digest for explicit version selection.

## Capture, review, publish

From the `bay` directory, copy `examples/profiles/daily` to a dedicated nonsecret directory and edit its files and `profile.json`. The minimal manifest is:

```json
{
  "version": 1,
  "files": [
    {"from":"vim/vimrc", "to":".vimrc", "mode":"managed"},
    {"from":"omp/config.yml", "to":".omp/agent/config.yml", "mode":"seed"}
  ]
}
```

`from` is a literal path below the manifest's directory; `to` is a literal path below the guest's `/home/dev`. There is no implicit directory inclusion. Each skill, config fragment or other resource must be listed separately. The manifest is JSON, not YAML; a mapped text file itself can be YAML. The image, project, channel and entry argv are **not** fields in this manifest.

```sh
bay profile diff --channel stable /path/to/curated/profile.json
# Inspect each - and + entry, its source, target, mode, and full text.
# Copy the 64 lowercase hex characters on the final `digest` line into DIGEST.
bay profile publish --channel stable --approve-scope "$DIGEST"
bay profile resolve @stable
```

`diff` compares against the approved head of that channel, or against an empty profile for a new channel. It stages a candidate, not a release. Review locally: previews of accepted files are **not redacted**. The `|` prefix is display framing, not file content. No file contents are printed when a file fails the capture/validation step. `publish` takes a digest, **not a path**; it never re-reads your working tree. A new source/target mapping or change of mode requires `--approve-scope`; a content-only change or removal doesn't. A different review for the same channel supersedes the earlier review. If a review is stale, diff again. Channel names start with a lowercase ASCII letter followed by at most 63 lowercase letters, digits, underscores or hyphens. Use the bare name with `--channel`, `@name` as a project reference. Options precede positionals.

To capture a single reviewed file outside the manifest directory without importing its neighbors:

```sh
bay profile diff-file --channel stable --mode managed --to .vimrc /explicit/path/to/vimrc
bay profile publish --channel stable --approve-scope "$DIGEST"
```

`diff-file` retains other entries at the approved channel head. Only the basename of the explicitly chosen source, not its absolute host path, enters the artifact. This does not edit your manifest: a subsequent full-manifest diff shows what that manifest alone would publish. Use the real curated source, not a stow/chezmoi symlink or a secret-manager template.

## Pin, follow, roll back

```sh
bay profile-set project-a @stable       # follow approved releases
bay profile-set project-b "$DIGEST"     # pin; also how to roll back this project
bay profile-set project-a @stable -- project-b project-c
bay profile resolve "$DIGEST"          # verify local published/installed bytes
```

To queue one ref on several projects, give the first ID and ref as usual, then `--` and the remaining IDs. These are exact registry IDs, not selectors; duplicates are errors. Bulk selection requires all listed projects to be registered, running or stopped, and eligible to change profile. Bay holds their project locks in ID order and checks every record and the ref before writing any selection. An unknown project, a worker, or a project awaiting repair therefore leaves every selection alone. This does not start or inspect a VM: guest file conflicts are detected at cold open. Use a digest if all cold opens must use identical bytes; `@stable` follows the approved head at each cold open.

Each project record is saved separately. On a save error Bay reports which IDs were confirmed, which to inspect, and which weren't attempted. A crash can also leave a partial selection: inspect `bay list --json` and rerun the same explicit command to finish.

Ref selection queues a change for cold open; attaching to a live workspace does not reload config. For channel-wide rollback, diff an existing local digest instead of a manifest: `bay profile diff --channel stable "$PREVIOUS_DIGEST"`, review the reverse diff, then publish that digest. Keep the last known-good digest. A rollback restores profile content only, not effects of running a plugin or database migration. Back up private project state separately.

Published bytes are keyed by SHA-256, independent of manifest order/whitespace. An archive carries the exact applied artifact. A restored pin is verified and installed locally; installing an archive does not publish a channel or implicitly trust the source machine's channel head. Nothing is fetched when a digest is missing. Local-only publication is the default. Use a signed channel to distribute a publisher's approvals; neither mode protects a registry against someone who can write it as the operator.

## Offline signed releases

A release contains the exact profile bundle plus an Ed25519 signature binding the protocol version, channel name, public key, positive sequence and SHA-256 bundle digest. No private key, environment, guest state or project authority is exported. Use a new channel name when moving from local publication to signed releases; Bay will not reinterpret an unsigned head as signed or replace a signed head with `publish`.

**Publisher:** use a dedicated signing identity in an operator-owned `0700` directory outside `BAY_HOME`, curated source trees, Git, vault imports, guest disks and project backups. Generate once; the new file is a `0600` Ed25519 PKCS#8 PEM. Key generation prints only the raw public key in lowercase hex. You can also use a separately generated, owner-only Ed25519 PKCS#8 PEM. Do not use your SSH login or a guest's key.

```sh
# SIGNER_DIR is a private directory on the signing machine; OUT is a new
# external release filename in a non-group/other-writable directory.
PUB=$(bay profile keygen --out "$SIGNER_DIR/team.pem")
bay profile trust --channel team --public-key "$PUB" --min-seq 1
bay profile diff --channel team /path/to/curated/profile.json
# Set DIGEST to the reviewed candidate, just as for local publication.
bay profile sign --channel team --key-file "$SIGNER_DIR/team.pem" --approve-scope "$DIGEST"
bay profile export-release --channel team --out "$OUT"
```

Signing advances the publisher's channel and allocates a strictly increasing sequence under its registry lock. `export-release` exports the already signed head without access to the private key; it does not overwrite an existing file. One signer registry is authoritative for this key/channel. Don't clone/roll back its counter or sign competing histories from multiple registries. For an intentional content rollback, review a previous digest and **sign a new higher-sequence decision**. For key rotation use a new named channel and enroll its new key explicitly.

**Recipient:** get the expected public key, channel and **minimum acceptable sequence** from the owner over a separate authenticated route, not from the file you're importing. The minimum matters for a new or rebuilt registry with no prior sequence history. Transport the release file separately (for example via removable media). No network connection or private signing key is needed:

```sh
bay profile trust --channel team --public-key "$PUB" --min-seq "$MIN_SEQUENCE"
bay profile inspect-release --channel team "$RECEIVED_FILE"
# Review the verified bytes and sequence, then copy the printed digest.
bay profile import-release --channel team --expect "$DIGEST" --approve-scope "$RECEIVED_FILE"
bay profile-set project-a @team        # follows this recipient's accepted releases
bay profile-set project-b "$DIGEST"    # pins these exact signed-and-verified bytes
```

`inspect-release` does not install anything. `import-release` independently re-verifies the file against the frozen key, channel, minimum, last accepted sequence, signature and expected digest; expansion of file mappings still requires `--approve-scope`. It installs verified bytes before atomically committing the new signed head and sequence. Skips are allowed; older and duplicate sequences are not. `resolve @team` rechecks the stored signature and bundle. Merely restoring a digest from a project backup never enrolls a signer or changes a channel. A bare digest authenticates **content**, not who approved it: verify a signed release before treating its digest as a signed pin. Protect the operator registry and its sequence history from tampering or restoring stale copies; offline verification cannot learn of a withheld update or revoke bytes already disclosed.

## What happens in the guest

* **Managed:** each designated path links to a read-only generation payload, all inside the guest. Existing unrelated files, unexpected or missing links, and modified generation bytes cause a conflict, not a merge. Updates remove only intact links from the previously applied generation, never private directories/files. An empty `files` array is a real release removing all managed mappings. A profile can explicitly source a private override (the example's `.vimrc.local`); Bay does not discover overrides itself.
* **Seed:** on first enrollment of a target, create an ordinary writable file only if missing. Preserve a preexisting regular file. Later edits, deletion, upstream changes, removal/re-addition and rollback do not overwrite or recreate it. If promoted to managed, back up and move any local file yourself before applying. A managed→seed change removes the verified managed link and respects the same once-only seed rule.
* **Private:** paths not mentioned by a release and not formerly managed are not read or updated. Parent directories may be created for declared targets but never recursively removed. The helper reserves `.bay-profile` inside guest home for generation data and durable activation records. Do not share, edit or symlink this directory.

Apply runs **quiescent**, as the guest user. It verifies the stream/digest and stages complete generations before changing `current`. A conflict discovered during preflight leaves the previous active pointer alone. The switch for shared managed paths is one atomic rename. New links can briefly dangle before the switch and obsolete links before cleanup; seeds are separate files, not an atomic namespace-wide snapshot. A durable intent lets a retry finish an interrupted activation before processing another digest. Do not launch applications against a failed or interrupted activation. There is no background live synchronization or forced destruction of conflicting paths.

On conflict, save private bytes somewhere not managed, and determine whether the correct fix is restoring a moved Bay link, backing up an occupied target and moving it aside, or selecting a different target in the profile. A modified generation payload itself must be restored from verified bytes or a known-good cold snapshot; simply pointing the project at another release does not declare drift safe. Fix the underlying conflict, then retry cold open. Do not run a concurrent untrusted writer during application: same-UID processes can tamper with their own files after provisioning.

## Disclosure limits

The curated root and traversed source subdirectories must not be group- or other-writable. Choose the manifest's directory deliberately on every diff: the channel stores approved artifact bytes, not a machine-specific trusted directory path.

Version 1 handles at most 128 entries, 512 KiB per text, 4 MiB total text and an 8 MiB canonical JSON artifact. Use printable UTF-8, LF and tabs. Paths have 1–16 components, each 1–128 ASCII letters, digits, dots, underscores, `+` or `-` (512 bytes total); `.` and `..`, overlapping/duplicate targets, reserved/credential-related paths and control characters are rejected. Regular sources must have a single link and no executable, special, group-write or other-write bits. Directory walks refuse symlinks; device nodes, FIFOs, sockets and hardlinks are not imported. Portable artifacts contain no archive member links or source filesystem modes. These mechanisms use Linux directory descriptors and `/proc/self/fd`; see [Go's traversal-resistant file API discussion](https://go.dev/blog/osroot) and [Linux `openat(2)`](https://man7.org/linux/man-pages/man2/openat.2.html).

The scanner rejects common credential names, assignments, tokens, private keys and auth helpers; **it cannot prove a file is safe to disclose**. Use fabricated examples to try profiles. Never put private transcripts, credentials, proxy/MCP transports or administrative sockets in a curated root. Review all content, including shell/editor configuration and skills that a guest application can execute or follow. No key material or host helper is required. Keep separate channels for separate audiences. An approved private disclosure already present in a guest, prior digest or backup cannot be revoked by changing a channel pointer.
