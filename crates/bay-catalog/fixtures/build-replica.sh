#!/usr/bin/env bash
# Build against the same isolated, verified source bundle as build-private-defra.sh.
set -euo pipefail
umask 077
test "$(id -u)" != 0
d=$(realpath -e -- "${1:?pass the private-defra build directory}")
rev=9c9d52ae78eb5075aac63994ddff08d16b6c9fdf
cargo=$(rustup which --toolchain nightly-2026-08-20 cargo)
fixture=$(realpath -e "$(dirname "$0")/replica.rs")
cd "$d"
echo '8ddfceeb53706364eec404844d1681ab3e9340887ed1cbb1264a2c6438ea3212  source.tar.gz' | sha256sum -c -
work=$(mktemp -d replica.XXXXXXXX)
mkdir "$work/src"
cp "$fixture" "$work/src/main.rs"
cp "defradb.rs-$rev/Cargo.lock" "$work/"
cat >"$work/Cargo.toml" <<EOF
[workspace]
[package]
name="bay-native-replica"
version="0.0.1"
edition="2024"
[dependencies]
defra-node={path="../defradb.rs-$rev/crates/entry-points/defra-node",default-features=false,features=["p2p"]}
defra-pinc={path="../defradb.rs-$rev/crates/database/pinc"}
defra-core={path="../defradb.rs-$rev/crates/foundation/defra-core"}
pinc="=0.1.0"
edge={path="../defradb.rs-$rev/crates/foundation/edge",features=["testing"]}
identity={path="../defradb.rs-$rev/crates/building-blocks/identity"}
crypto={path="../defradb.rs-$rev/crates/foundation/crypto"}
serde_json="1"
[patch.crates-io]
regolith={git="https://github.com/sourcenetwork/regolith",tag="v0.2.6"}
[profile.dev]
debug=0
EOF
env -i HOME="$d" PATH="${cargo%/*}:/usr/bin:/bin" CARGO_HOME="$d/cargo" GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0 \
    "$cargo" tree --manifest-path "$work/Cargo.toml" --edges normal >"$work/graph"
env -i HOME=/tmp PATH=/usr/bin:/bin bwrap --unshare-all --die-with-parent --new-session \
    --ro-bind /usr /usr --symlink usr/bin /bin --ro-bind /lib /lib --ro-bind /lib64 /lib64 \
    --proc /proc --dev /dev --tmpfs /tmp --ro-bind "${cargo%/bin/cargo}" /rust \
    --bind "$d" /fixture --chdir "/fixture/$work" --setenv CARGO_HOME /fixture/cargo \
    --setenv CARGO_TARGET_DIR /fixture/target --setenv PATH /rust/bin:/usr/bin:/bin \
    -- /rust/bin/cargo build --offline --locked -j "${CARGO_BUILD_JOBS:-1}"
printf 'BAY_REPLICA=%q\n' "$d/target/debug/bay-native-replica"
