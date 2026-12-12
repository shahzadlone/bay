#!/bin/sh
# Run from any cwd. Only writes Bay build artifacts. Optional arg: verified local release directory.
set -eu
umask 077
base=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd -P)/.build
verify() (
  cd -- "$1" && sha256sum -c - <<'SHA'
bf62cd2341690ae109d95f43dc1e7fffc5c2848710e28c40556e51d9e97b430a  msb
2b7ac057570c7b83ea418ddb88e5b6f1767427c3bf341837cc47123fdc83e161  libkrunfw.so.5.6.1
SHA
)
case $# in
  0) if [ -d "$base/runtime" ]; then
       verify "$base/runtime" && [ -x "$base/runtime/msb" ] || { echo 'invalid existing runtime; refusing to overwrite' >&2; exit 1; }
       printf 'BAY_MSB=%s/runtime/msb\n' "$base"
       exit 0
     fi ;;
  1) ;;
  *) echo 'usage: sh scripts/runtime.sh [local release directory]' >&2; exit 2 ;;
esac
mkdir -p "$base"
stage=$(mktemp -d "$base/runtime-install.XXXXXX")
trap 'if [ -d "$stage" ]; then rm -f -- "$stage/msb" "$stage/libkrunfw.so.5.6.1"; rmdir -- "$stage"; fi' EXIT
url=https://github.com/superradcompany/microsandbox/releases/download/v0.8.4
if [ "$#" -eq 1 ]; then
  if [ -f "$1/msb-linux-x86_64" ]; then
    cp -- "$1/msb-linux-x86_64" "$stage/msb"
    cp -- "$1/libkrunfw-linux-x86_64.so" "$stage/libkrunfw.so.5.6.1"
  else
    cp -- "$1/msb" "$stage/msb"
    cp -- "$1/libkrunfw.so.5.6.1" "$stage/libkrunfw.so.5.6.1"
  fi
else
  curl -q --proto '=https' --proto-redir '=https' --fail --location --retry 2 --output "$stage/msb" "$url/msb-linux-x86_64"
  curl -q --proto '=https' --proto-redir '=https' --fail --location --retry 2 --output "$stage/libkrunfw.so.5.6.1" "$url/libkrunfw-linux-x86_64.so"
fi
verify "$stage"
chmod 0500 "$stage/msb"; chmod 0400 "$stage/libkrunfw.so.5.6.1"
if [ -e "$base/runtime" ]; then
  cmp -- "$base/runtime/msb" "$stage/msb" && cmp -- "$base/runtime/libkrunfw.so.5.6.1" "$stage/libkrunfw.so.5.6.1" || { echo 'different existing runtime; refusing to overwrite' >&2; exit 1; }
else
  mv -T -- "$stage" "$base/runtime"
fi
printf 'BAY_MSB=%s/runtime/msb\n' "$base"
