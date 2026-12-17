# `bay.bwf.plugin-js.1` — experimental source interchange

This is one closed Linux lab profile, **not** general BWF v1, a Bay backup, a Gents pack or an installer. Use a quiescent, disposable source and trusted private parent directories. No concurrent writers. The profile carries text, not a source tree's permissions, ownership, attributes or timestamps.

```sh
pin=$(bay-bwf pack SOURCE_DIR EVIDENCE_JSON OUT_JSON) || exit 1
bay-bwf inspect OUT_JSON "$pin"
bay-bwf unpack OUT_JSON "$pin" DEST_DIR
```

Keep the lowercase SHA-256 of **all envelope bytes** separately. On another host use a trusted channel for the pin; a digest delivered by the untrusted sender does not prove origin. `pack` creates a new file outside the source. `unpack` checks the pin before decoding, validates the entire record, creates a new private directory containing only the two files and prints the compact evidence object. Both commands stage in the destination parent and publish by no-replace rename. Inputs must have no symlink components; files must be regular with one link. No merge, overwrite, execution, implicit install, crash-durability or concurrent-snapshot guarantee.

`inspect` validates the same pinned bytes without creating a tree. It reports the profile, requirements, paths, byte lengths, content digests and historical references, never source text. The [independent Python reader](../reader.py) checks the handoff against the author's build before Rust publishes the recipient source. Both readers enforce the closed profile; neither authenticates a sender. Publication syncs files, new directories and the destination parent. A reported post-rename failure means the output may already be present: inspect it before retrying. These checks do not establish power-loss safety.

## Wire rules

The envelope is one UTF-8 JSON object, at most 1,048,576 bytes. No BOM, whitespace outside strings, trailing newline, duplicate, omitted, extra or reordered fields. Unsigned decimal byte counts use no leading zeros. Emit Unicode literally except `"` and `\` (backslash-escaped) and U+0000–001F (use `\b`, `\t`, `\n`, `\f`, `\r` where available, otherwise `\u00xx` with lowercase hex). Never escape `/`. Reject other encodings, versions and requirements.

Fields in **wire order**:

1. `"version":"bay.bwf.plugin-js.1"`, `"kind":"plugin"`, `"id":"bayapp"`, `"spec":{"language":"js"}`, `"requirements":["managed-only","no-install"]`. No fallback to native execution or permission to run anything.
2. `files`: exactly two objects, first `src/main.js`, then `tests/basic.json`. Object order: `path`, `bytes`, `digest`, `text`. `text` is the exact UTF-8 source, 0–65,536 bytes per file, no NUL. Preserve line endings and Unicode without normalization. Compute length and SHA-256 on the **decoded file bytes**. Paths are literal; no alternate spellings, extra entries or directory records. Neither JavaScript nor the test vector is interpreted here.
3. `evidence`: `issuer`, `source_digest`, `artifact_digest`, `archive_digest`, `receipt_id`, in that order. `issuer` matches `did:key:[A-Za-z0-9]{1,128}` in full (syntax only). Each other value and each file `digest` is a string matching `sha256:[0-9a-f]{64}` in full. The host's separate evidence input is the same exact object, at most 4,096 bytes; field order and JSON whitespace are flexible **only there**.

These five host-supplied references describe a historical Gents build. The Gents source digest is **not** the envelope or a file digest. The host must check the revision and receipt linkage separately. No signature, passing test, authorization, capability, recipe or local verification follows from these references. Recipients need their own review and build.

## Interoperability vector

Use `// café\r\nmodule.exports = x => x;` (34 bytes, literal UTF-8 `é`, CRLF, no final newline) and `{"input":3,"expect":3}\n` (23 bytes, final LF). With issuer `did:key:zLab123` and the four `sha256:` values formed by repeating `a`, `b`, `c`, `d` respectively 64 times, the envelope is **866 bytes**, SHA-256 `75968674734478ad96f1d52c301775935d68008ec5b2c7e1a9dcaca67ae97a2f`. See [the executable vector and rejection cases](tests/profile.rs).
