#!/bin/sh
# Explicit networked preparation for build.py. Never called by `bay open`.
set -eu
umask 077
bay=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
mkdir -p "$bay/.build/apks"
fetch(){ sha=$1;dest=$2;url=$3; if test -f "$dest";then printf '%s  %s\n' "$sha" "$dest"|sha256sum -c -;return;fi;tmp=$(mktemp "${dest}.XXXXXX");if curl -q --proto '=https' --proto-redir '=https' --fail --silent --show-error --location "$url" -o "$tmp" && printf '%s  %s\n' "$sha" "$tmp"|sha256sum -c -;then mv "$tmp" "$dest";else rm -f "$tmp";return 1;fi; }
case ${1:-} in ''|--pi) ;; *) echo 'usage: fetch-inputs.sh [--pi]' >&2;exit 2;;esac
for lock in "$bay/images/apks.sha256" "$bay/images/git-apks.sha256";do while read -r sha file;do fetch "$sha" "$bay/.build/apks/$file" "https://dl-cdn.alpinelinux.org/alpine/v3.23/main/x86_64/$file";done <"$lock";done
if test "${1:-}" = --pi;then fetch 14ec898a01f6d0b7ab5a7ce4f91727a34f643ad4061bf1da33bdf3b9a0b242a0 "$bay/.build/pi-linux-x64.tar.gz" https://github.com/earendil-works/pi/releases/download/v1.9.1/pi-linux-x64.tar.gz;fi
