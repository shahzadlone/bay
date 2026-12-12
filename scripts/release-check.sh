#!/bin/sh
set -eu
umask 077
fail() { printf 'release-check: %s\n' "$*" >&2; exit 1; }

cd -- "$(dirname -- "$0")/.."
root=$(pwd -P)
[ "$(uname -s)/$(uname -m)" = Linux/x86_64 ] || fail 'requires a native Linux x86-64 host'
[ "$#" -le 1 ] || fail 'usage: sh scripts/release-check.sh [go-executable]'
go=${1:-go}
if [ "$#" -eq 0 ] && [ -x .build/toolchain/go/bin/go ]; then go=.build/toolchain/go/bin/go; fi
go=$(command -v "$go") || fail 'local Go toolchain not found (set make variable GO)'
go=$(realpath -e -- "$go")
PATH=/usr/bin:/bin; export PATH
for tool in make cc python3 git readelf sha256sum; do
    command -v "$tool" >/dev/null || fail "missing required tool: $tool"
done
[ -x /usr/bin/zstd ] || fail 'missing required tool: /usr/bin/zstd'
parent=$(realpath -e -- "${TMPDIR:-/tmp}") || fail 'TMPDIR must exist'
work=$(mktemp -d -- "$parent/bay-check.XXXXXXXX") || fail 'cannot create private scratch directory under TMPDIR'
out=
cleanup() {
    rm -rf -- "$work"
    if [ -n "$out" ]; then rm -rf -- "$out"; fi
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
mkdir -p "$root/.build/gocache"
out=$(mktemp -d -- "$root/.build/release-check.XXXXXXXX")
mkdir "$work/home" "$work/config" "$work/data" "$work/state" "$work/cache" "$work/run" "$work/tmp"

# Do not inherit BAY_* hardware-test opt-ins, credentials, Go/Git settings,
# proxy configuration or MAKEFLAGS from a developer shell.
env -i PATH="$PATH" LC_ALL=C HOME="$work/home" XDG_CONFIG_HOME="$work/config" \
    XDG_DATA_HOME="$work/data" XDG_STATE_HOME="$work/state" XDG_CACHE_HOME="$work/cache" \
    XDG_RUNTIME_DIR="$work/run" BAY_HOME="$work/registry" TMPDIR="$work/tmp" GOTMPDIR="$work/tmp" \
    GOCACHE="$root/.build/gocache" GOTOOLCHAIN=local GOPROXY=off GOSUMDB=off GOENV=off GOWORK=off \
    GOOS=linux GOARCH=amd64 GOAMD64=v1 GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0 \
    /bin/sh -eu -s -- "$go" "$out" <<'CHECK'
go=$1; out=$2
python3 -I -B -c 'import sys; sys.exit(0 if sys.version_info >= (3,11) else "release-check requires Python 3.11+")'
[ "$("$go" env GOHOSTOS)/$("$go" env GOHOSTARCH)" = linux/amd64 ] || { echo 'requires a native linux/amd64 Go toolchain' >&2; exit 1; }
# Match the offline image recipe's guest build flags; compile each command once.
GOFLAGS='-buildvcs=false -ldflags=-buildid=' make build GO="$go" BINDIR="$out"
for binary in "$out/bay" "$out/bay-guest"; do
    headers=$(readelf -lW "$binary")
    case $headers in *INTERP*|*DYNAMIC*) echo "not a static executable: $binary" >&2; exit 1;; esac
done

make check GO="$go"
make test GO="$go" TESTFLAGS=-count=1
python3 -I -B -m unittest discover -s tests/e2e -p 'test_*.py' -v
# Includes TestVerifyWithoutRegistry (authenticated inventory, wrong key, truncated end).
CGO_ENABLED=1 CC=cc "$go" test -race -count=1 -v ./internal/core ./internal/profile ./internal/policy ./internal/transfer ./internal/workflow

owner=$("$out/bay" init)
reopened=$("$out/bay" owner)
projects=$("$out/bay" list)
case $owner in *[!0123456789abcdef]*) echo 'unexpected registry owner format' >&2; exit 1;; esac
[ "${#owner}" = 32 ] && [ "$owner" = "$reopened" ] && [ -z "$projects" ] || { echo 'empty registry round-trip failed' >&2; exit 1; }

{
    printf 'source_revision='; git rev-parse --verify HEAD
    changes=$(git status --porcelain -- .)
    if [ -n "$changes" ]; then echo 'source_tree=dirty'; else echo 'source_tree=clean'; fi
    "$go" version
    sha256sum -- "$go"
    "$go" version -m "$out/bay" "$out/bay-guest"
    git --version; cc --version; python3 --version; make --version
    echo 'local_gate=passed (no KVM, fleet, or physical recovery trial)'
} > "$out/identity.txt"
(cd "$out" && sha256sum bay bay-guest > SHA256SUMS)
cat "$out/identity.txt" "$out/SHA256SUMS"
CHECK
printf 'Local release check passed. Binaries and receipt: %s\n' "$out"
out=  # retain only successful artifacts
