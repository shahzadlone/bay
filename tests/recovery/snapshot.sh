#!/bin/sh
# Only the private raw disk attached by scripts/rust-snapshot.py.
set -eu -o pipefail
umask 077
ulimit -c 0
if test "$(id -u)" = 0; then
    test "$$" = 1 || exit 1
    trap 'echo snapshot-exit=$?; poweroff -f' EXIT
    export PATH=/bin:/sbin:/usr/bin:/usr/sbin
    mount -t devtmpfs devtmpfs /dev
    mount -t proc proc /proc
    mount -t sysfs sysfs /sys
    exec </dev/ttyS0 >/dev/ttyS0 2>&1
    test "$(ls /sys/class/net)" = lo
    mkdir /scratch
    mount -t btrfs /dev/vda /scratch
    chown dev:dev /scratch
    chmod 0700 /scratch
    /ldconfig -X -i -f /dev/null /lab
    cd /scratch
    su -s /bin/sh dev -c 'exec /snapshot-init writer'
    cd /
    umount /scratch
    echo BAY snapshot-complete
    exit 0
fi

test "${1:-}" = writer && test "$PWD" = /scratch && grep -qw 'rdinit=/snapshot-init' /proc/cmdline || exit 1
export HOME=/scratch BAY_HOME=/scratch/store/state LC_ALL=C
bay() { LD_LIBRARY_PATH=/lab /bay "$@"; }
subvol() { LD_LIBRARY_PATH=/lab /btrfs subvolume "$@" >/dev/null; }
refuse() {
    reason=$1; shift
    if bay "$@" >log 2>&1; then echo 'unexpected success'; exit 1; fi
    grep -Fq "$reason" log || { cat log; exit 1; }
}
subvol create store
bay init >/dev/null
subvol create editor
mkdir editor/empty
printf before >editor/file
ln editor/file editor/alias
ln -s file editor/link
chmod 750 editor/file
# The writer has flushed and closed the file. Only snapshot creation is
# inside this fence; resume edits before Bay inventories a single entry.
sync
read -r start _ </proc/uptime
subvol snapshot -r editor frozen
read -r end _ </proc/uptime
printf after >editor/alias
mv editor/file editor/new
printf added >editor/later
if (printf poison >frozen/file) 2>/dev/null; then exit 1; fi
id=$(bay enroll frozen --from "$PWD/frozen" --network off --quiesced --yes)
ws=$BAY_HOME/workspaces/$id
printf draft >"$ws/project/file"
bay checkpoint --id "$id" extract origin --out "$PWD/saved" >/dev/null
bay checkpoint --id "$id" extract origin --verify "$PWD/saved" >/dev/null
test "$(cat saved/file)" = before && test "$(cat saved/link)" = before || exit 1
test "$(stat -c %i saved/file)" = "$(stat -c %i saved/alias)"
test "$(stat -c %a saved/file)" = 750
test -d saved/empty && test ! -e saved/later && test ! -e saved/new || exit 1
test "$(cat editor/new)" = after && test "$(cat "$ws/project/alias")" = draft || exit 1
echo "BAY frozen write refused; independent Beginning, editor and Draft; snapshot uptime $start -> $end"
subvol create editor/extra
printf indispensable >editor/extra/child
subvol snapshot -r editor incomplete
test -f editor/extra/child && test ! -e incomplete/extra/child || exit 1
test "$(stat -c %i incomplete/extra)" = 2
refuse 'nested mount or subvolume' enroll nested --from "$PWD/editor" --quiesced -n
refuse 'nested subvolume omitted' enroll omitted --from "$PWD/incomplete" --quiesced -n
refuse 'nested subvolume omitted' enroll stub --from "$PWD/incomplete/extra" --quiesced -n
echo 'BAY live nesting, frozen omission and direct stub rejected'
bay keygen "$PWD/key"
subvol create "$ws/home/nested"
printf private >"$ws/home/nested/note"
subvol snapshot store copy
export BAY_HOME=/scratch/copy/state
home=$BAY_HOME/workspaces/$id/home
test "$(stat -c %i "$home/nested")" = 2
refuse 'unsupported workspace entry' export --id "$id" --key "$PWD/key" --out "$PWD/incomplete.bay"
test ! -e incomplete.bay
# Removing the synthetic omission in the writable copy is not recovery.
# A genuine empty directory on the same filesystem must still be accepted.
rmdir "$home/nested"
mkdir "$home/nested"
bay export --id "$id" --key "$PWD/key" --out "$PWD/complete.bay" --verify >/dev/null
test -s complete.bay && test "$(cat "$ws/home/nested/note")" = private || exit 1
echo 'BAY omitted home refused before publication; ordinary empty directory passed'
