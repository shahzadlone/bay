#!/bin/sh
# Build from a trusted checkout and pre-fetched dependencies, without installing
# over a release. Publish only after running the extracted host in a fresh home.
set -eu
umask 077
cd -- "$(dirname -- "$0")/.."
root=$(pwd -P)
[ "$(uname -sm)" = 'Linux x86_64' ] && [ "$(id -u)" != 0 ] || {
    echo 'requires unprivileged Linux x86-64' >&2; exit 1;
}
mkdir -p .build
work=$(mktemp -d "$root/.build/rust-package.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
mkdir "$work/home" "$work/kit"
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
export HOME="$work/home" CARGO_TARGET_DIR="$root/target" RUSTUP_AUTO_INSTALL=0
export CARGO_PROFILE_RELEASE_STRIP=symbols
unset CARGO_ENCODED_RUSTFLAGS
export RUSTFLAGS="--remap-path-prefix=$root=/bay --remap-path-prefix=$CARGO_HOME=/cargo --remap-path-prefix=$RUSTUP_HOME=/rustup -Clink-arg=-Wl,--build-id=none"
cargo build --frozen --release --target x86_64-unknown-linux-gnu -p bay-cli
python3 -I scripts/rust-guest-image.py
install -m 500 target/x86_64-unknown-linux-gnu/release/bay "$work/kit/bay"
install -m 400 .build/rust-guest-image/shell.tar "$work/kit/shell.tar"
(
    cd "$work/kit"
    sha256sum bay shell.tar > SHA256SUMS
    tar --format=ustar --mtime=@0 --owner=0 --group=0 --numeric-owner -cf ../preview.tar bay shell.tar SHA256SUMS
)
# Exercise the operator's exact no-clobber verification path. These local
# build hashes are a consistency check, not independent signer approval.
sha=$(sha256sum "$work/preview.tar")
host=$(sha256sum "$work/kit/bay")
guest=$(sha256sum "$work/kit/shell.tar")
python3 -I scripts/rust-verify-kit.py "$work/preview.tar" \
    --archive-sha256 "${sha%% *}" --host-sha256 "${host%% *}" \
    --guest-sha256 "${guest%% *}" --out "$work/check"
(
    cd "$work/check"
    run() { env -i PATH=/usr/bin:/bin HOME="$work/home" BAY_HOME="$work/state" ./bay "$@"; }
    run version
    owner=$(run init)
    test -n "$owner" && test "$owner" = "$(run owner)"
    test "$(run list --json)" = '[]'
    digest=$(sha256sum shell.tar)
    test "$(run image add --sha256 "${digest%% *}" shell.tar)" = "${digest%% *}"
)
python3 -I scripts/rust-workspaces.py --bay "$work/check/bay"
test "$(sha256sum "$work/preview.tar")" = "$sha"
out="$root/.build/bay-preview-linux-x86_64-${sha%% *}.tar"
if ! ln -- "$work/preview.tar" "$out" 2>/dev/null; then
    test -f "$out" && test ! -L "$out" && cmp "$work/preview.tar" "$out" || exit 1
fi
sha256sum "$out"
