#!/bin/sh
# Runs real guest processes; no host homes, auth, network or shared mounts.
set -eu
umask 077
bay=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
fixtures=${BAY_E2E_FIXTURES:-$bay/../notes/experiments/bay/local/experiments/.lab}
msb=${BAY_MSB:-$fixtures/microtools/msb/msb}
case "$msb" in /*) ;; *) echo 'BAY_MSB or its fixture root must be an absolute path' >&2; exit 2;; esac
fw=${BAY_MSB_FIRMWARE:-$(dirname "$msb")/libkrunfw.so.5.6.1}
image=${BAY_TEST_IMAGE:-$bay/.build/guest-image.tar}
tag=bay-guest:local
if test "${1:-}" = pi;then tag=bay-pi:local;image=${BAY_TEST_IMAGE:-$bay/.build/guest-pi-image.tar};fi
t=$(mktemp -d /tmp/bg.XXXXXX)
ms() { env -i HOME="$t/h" MSB_HOME="$t/m" TMPDIR="$t/tmp" PATH=/usr/bin:/bin TERM=xterm-256color "$msb" "$@"; }
cleanup(){ ms --local stop test >/dev/null 2>&1 || :; ms --local rm test >/dev/null 2>&1 || :; rm -rf -- "$t"; }
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
mkdir -p "$t/m/lib" "$t/h" "$t/tmp" "$t/src/sub"
ln -s "$fw" "$t/m/lib/libkrunfw.so.5"; ln -s libkrunfw.so.5 "$t/m/lib/libkrunfw.so"
cd "$t"
export HOME="$t/h" GIT_CONFIG_NOSYSTEM=1
printf 'seed\n' >src/sub/file
git -C src init -q -b main; git -C src add sub/file; git -C src -c user.name=dev -c user.email=dev@localhost commit -qm fixture
git -C src bundle create ../seed HEAD --branches
ms image load -i "$image"
ms --local create --quiet --name test --cpus 1 --memory 1024M --pull never --no-net --root-disk 2G "$tag"
g(){ ms --local exec --stream test -- /usr/local/bin/bay-guest "$@"; }; x(){ g exec -- "$@"; }
g init <seed
test "$(x id -u)" = 1000
test "$(x cat sub/file)" = seed
x vim -Nu NONE -n -es sub/file -c 'normal! Goedited' -c wq
test "$(x tail -n1 sub/file)" = edited
printf '%s' '{"mode":"exec","argv":["/bin/sh","-c","echo BAY_VISIBLE_ENTRY;echo once >>runs"],"cwd":"/work/repo"}'|g configure
g ensure; "$bay/images/tty-proof.py" "$msb" "$t";g ensure
g quiesce;g ensure;test "$(x cat runs)" = once;g quiesce
printf '%s' '{"mode":"shell","argv":["/bin/sh"],"cwd":"/work/repo"}' |g configure
g ensure
pane=$(g inspect|jq -er 'select(.live)|.pane'); g ensure
test "$(g inspect|jq -er 'select(.live)|.pane')" = "$pane"
sock=/home/dev/.bay/tmux.sock
x tmux -S "$sock" send-keys -t bay 'cd sub' Enter
# Waiting is bounded to a single interactive shell command, not a VM boot.
x sh -ec 'for i in $(seq 1 100);do test "$(tmux -S "$1" display -p -t bay "#{pane_current_path}")" != /work/repo && exit 0; sleep .02;done;exit 1' sh "$sock"
g quiesce; g inspect|jq -e '.live==false and .cwd=="/work/repo/sub"' >/dev/null
g ensure; g inspect|jq -e '.live and .cwd=="/work/repo/sub"' >/dev/null; g quiesce
x sh -ec 'mkdir -p "$HOME/.omp/agent";printf "setupVersion: 3\nstartup:\n  setupWizard: false\n" >"$HOME/.omp/agent/config.yml"'
printf '%s' '{"mode":"omp","argv":["omp","--offline"],"cwd":"/work/repo/sub"}' |g configure
g ensure
# A real /new boundary creates an OMP-native transcript without a provider.
x sh -ec 'for i in $(seq 1 120);do if tmux -S "$1" capture-pane -p -t bay |grep -q no-model;then exit 0;fi;sleep .05;done;exit 1' sh "$sock"
x tmux -S "$sock" send-keys -t bay '/new' Enter
x sh -ec 'for i in $(seq 1 150);do if find "$HOME/.omp/agent/sessions" -name "*.jsonl" -print 2>/dev/null|grep -q .; then exit 0;fi;sleep .05;done;tmux -S "$1" capture-pane -p -t bay;exit 1' sh "$sock"
cid=$(g inspect|jq -er '.conversation|select(length==36)')
g quiesce; ms --local stop test; ms --local start test; g ensure
g inspect|jq -e --arg id "$cid" '.live and .conversation==$id and .cwd=="/work/repo/sub"'
if test "${1:-}" = pi;then
  g quiesce; x pi --version
  # Two synthetic, schema-valid Pi user-message histories. The real interactive
  # client must render the selected history rather than choosing the newest.
  chosen=00000000-0000-4000-8000-000000000001
  other=00000000-0000-4000-8000-000000000002
  for id in "$chosen" "$other";do
    x sh -ec 'd="$HOME/.pi/agent/sessions";mkdir -p "$d";cat >"$d/test_$1.jsonl"' sh "$id" <<EOF
{"type":"session","version":3,"id":"$id","timestamp":"2026-01-01T00:00:00.000Z","cwd":"/work/repo/sub"}
{"type":"message","id":"abc00123","parentId":null,"timestamp":"2026-01-01T00:00:01.000Z","message":{"role":"user","content":"fixture $id","timestamp":1767225601000}}
EOF
  done
  printf '{"mode":"pi","argv":["pi","--offline","--approve"],"cwd":"/work/repo/sub","conversation":"%s"}' "$chosen"|g configure
  for pass in warm cold;do
    g ensure
    x sh -ec 'for i in $(seq 1 120);do if tmux -S "$1" capture-pane -p -S -200 -t bay|grep -Fq "fixture $2";then exit 0;fi;sleep .05;done;tmux -S "$1" capture-pane -p -S -200 -t bay;exit 1' sh "$sock" "$chosen"
    test "$(x cat /home/dev/.bay/pi-active)" = "$chosen"
    g inspect|jq -e --arg id "$chosen" '.live and .conversation==$id and .cwd=="/work/repo/sub"'
    g quiesce;test "$pass" = cold || { ms --local stop test;ms --local start test; }
  done
  x rm "/home/dev/.pi/agent/sessions/test_$chosen.jsonl"
  if g ensure;then echo 'missing Pi history unexpectedly accepted' >&2;exit 1;fi
fi
