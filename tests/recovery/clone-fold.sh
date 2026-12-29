#!/bin/sh
# PID 1 in the dedicated, diskless clone lab. Never mount on the operator host.
set -eu
[ "$$" = 1 ] || exit 1
export PATH=/bin:/sbin:/usr/bin:/usr/sbin
if [ "${1:-}" != switched ]; then
    test -d /clone-root
    mount -t proc proc /proc
    grep -qw 'rdinit=/clone-fold' /proc/cmdline || exit 1
    umount /proc
    # Switch out of initramfs so the normal Process launcher can pivot its root.
    mount -t tmpfs -o size=512m tmpfs /mnt
    cp -a /clone-root/. /mnt/
    cp /clone-fold /mnt/run-fold
    cp /bin/busybox /mnt/usr/bin/busybox
    cp /lib/ld-musl-x86_64.so.1 /mnt/usr/lib/
    exec switch_root /mnt /usr/bin/bash /run-fold switched
fi
busybox mount -t proc proc /proc
busybox grep -qw 'rdinit=/clone-fold' /proc/cmdline || exit 1
trap 'echo clone-fold-exit=$?; busybox poweroff -f' EXIT
busybox mount -t devtmpfs devtmpfs /dev
busybox mount -t sysfs sysfs /sys
exec </dev/ttyS0 >/dev/ttyS0 2>&1
test "$(busybox ls /sys/class/net)" = lo
ip link set lo up
mkdir -p /dev/pts /dev/shm
busybox mount -t devpts -o mode=0620,ptmxmode=0666 devpts /dev/pts
busybox mount -t tmpfs -o mode=1777,size=16m tmpfs /dev/shm
busybox mount -t tmpfs -o mode=1777,size=5g,casefold=utf8-12.1.0 tmpfs /tmp
busybox mount -t cgroup2 none /sys/fs/cgroup
group=/sys/fs/cgroup/operator
mkdir "$group"
chown 1000:1000 "$group" "$group/cgroup.procs" "$group/cgroup.threads"
echo $$ > "$group/cgroup.procs"
ulimit -c 0
umask 077
setpriv --reuid=1000 --regid=1000 --clear-groups /usr/bin/python3 -IBSu \
    /lab/scripts/rust-clone.py --bay /bay --casefold /tmp
test -z "$(busybox ls -A /tmp)"
echo 'BAY clone-fold-complete'
