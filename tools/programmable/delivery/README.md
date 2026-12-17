# Offline lab/double build and preflight

Optional research tool for the two synthetic JavaScript revisions in [the lab](../../../docs/design/workspace-stack-lab.md#1-which-bay-projects-can-become-afterburner-packages). Not an installer. No registry, project discovery hooks, account, model, custom source or running service. The package coordinate stays `lab/double@0.1.0`; `double` and `triple` select different `source/main.js` bytes. They are not the managed workflow application.

Use an unprivileged Linux x86-64 host with [Bay Process prerequisites](../../../docs/reference/rust.md), executable `/tmp`, Rust 1.85.1 and the exact binaries printed by `discover` (SHA-256 of **extracted executables**). Prepare [Burn 0.3.4](https://github.com/afterburner-sh/afterburner/releases/tag/v0.3.4), [Javy 8.1.1](https://github.com/bytecodealliance/javy/releases/tag/v8.1.1) and [Gents rc8](https://github.com/gents-ai/gents/releases/tag/v1.0.0-rc8) separately. The Bay pin is the lab preview, not any release with the same version. From the repository root, with `BURN`, `JAVY`, `GENTS` pointing to the executables:

```bash
export CARGO_TARGET_DIR="$PWD/.build/delivery-target"
m=tools/programmable/delivery/Cargo.toml
cargo build --manifest-path "$m" --locked -j2
bin="$CARGO_TARGET_DIR/debug/bay-delivery"
"$bin" discover
work=$(mktemp -d)
"$bin" build --bay target/release/bay --target burn --revision double \
  --burn "$BURN" --javy "$JAVY" --out "$work/a.afb" > "$work/a.json"
"$bin" build --bay target/release/bay --target gents --revision triple \
  --gents "$GENTS" --out "$work/b.afb" > "$work/b.json"
"$bin" inspect --target burn --revision double --file "$work/a.afb" \
  --pin "$(jq -er .candidate.artifact_sha256 "$work/a.json")"
cargo test --manifest-path "$m" --locked -j2
cargo clippy --manifest-path "$m" --locked -j2 --all-targets -- -D warnings
```

Each build runs the explicit compiler in a fresh network-off Process Draft (30-second guest timeout), checks actual output members and publishes only to a new file. Keep the JSON from the trusted build separately: recompilation can change bytes. `inspect` takes an independent lowercase SHA-256. It checks the fixed source and metadata, sealed manifold and target-specific member inventory, not provenance, compiled semantics or safety. Source-only fallback, extra or missing files, altered imports, wrong revision and wrong pins are refused. The profile is deliberately narrower than all valid `.afb` archives (1 MiB compressed, 5 MiB decoded). No redistribution approval, Gents pack wrapping, installation, invocation or rollback is provided by this tool.
