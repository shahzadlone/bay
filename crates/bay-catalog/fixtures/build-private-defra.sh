#!/usr/bin/env bash
# Keep DefraDB's compiler, dependency graph and lock separate from Bay's.
set -euo pipefail
umask 077
test "$(id -u)" != 0
cd "$(dirname "$0")/../../.."
mkdir -p .build
d=$(mktemp -d "$PWD/.build/private-defra.XXXXXXXX")
rev=9c9d52ae78eb5075aac63994ddff08d16b6c9fdf
cargo=$(rustup which --toolchain nightly-2026-08-20 cargo)
cp crates/bay-catalog/fixtures/private-defra.rs "$d/main.rs"
cd "$d"
echo "Building in $d" >&2
env -i PATH=/usr/bin:/bin curl -qfsSL "https://codeload.github.com/sourcenetwork/defradb.rs/tar.gz/$rev" -o source.tar.gz
echo '8ddfceeb53706364eec404844d1681ab3e9340887ed1cbb1264a2c6438ea3212  source.tar.gz' | sha256sum -c -
tar xzf source.tar.gz
mkdir -p minimal/src cargo target
mv main.rs minimal/src/
cp "defradb.rs-$rev/Cargo.lock" minimal/
cat >minimal/Cargo.toml <<EOF
[workspace]

[package]
name = "bay-private-defra"
version = "0.0.1"
edition = "2024"
rust-version = "1.100"

[dependencies]
defra-node = { path = "../defradb.rs-$rev/crates/entry-points/defra-node", default-features = false, features = ["http", "native"] }
identity = { path = "../defradb.rs-$rev/crates/building-blocks/identity" }
crypto = { path = "../defradb.rs-$rev/crates/foundation/crypto" }
edge = { path = "../defradb.rs-$rev/crates/foundation/edge", features = ["testing"] }

[patch.crates-io]
regolith = { git = "https://github.com/sourcenetwork/regolith", tag = "v0.2.6" }

[profile.dev]
debug = 0
incremental = true
EOF
# Resolve the reduced graph from the pinned workspace lock, then build offline.
env -i HOME="$d" PATH="${cargo%/*}:/usr/bin:/bin" CARGO_HOME="$d/cargo" GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0 \
    "$cargo" tree --manifest-path minimal/Cargo.toml --edges normal >graph
env -i HOME=/tmp PATH=/usr/bin:/bin bwrap --unshare-all --die-with-parent --new-session \
    --ro-bind /usr /usr --symlink usr/bin /bin --ro-bind /lib /lib --ro-bind /lib64 /lib64 \
    --proc /proc --dev /dev --tmpfs /tmp --ro-bind "${cargo%/bin/cargo}" /rust \
    --bind "$d" /fixture --chdir /fixture/minimal --setenv CARGO_HOME /fixture/cargo \
    --setenv CARGO_TARGET_DIR /fixture/target --setenv PATH /rust/bin:/usr/bin:/bin \
    -- /rust/bin/cargo build --offline --locked -j "${CARGO_BUILD_JOBS:-3}"
printf 'BAY_DEFRA_NODE_BIN=%q\n' "$d/target/debug/bay-private-defra"
