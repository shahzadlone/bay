#!/bin/sh
# Diskless archive recovery unless the separate reboot fixture is present.
set -eu -o pipefail
umask 077
ulimit -c 0
if [ "$(id -u)" = 0 ]; then
    trap 'echo recovery-init-exit=$?; poweroff -f' EXIT
    export PATH=/bin:/sbin:/usr/bin:/usr/sbin
    # Bubblewrap needs a pivotable root, not the kernel's initial rootfs.
    if test -x /usr/bin/bwrap && test "${1:-}" != switched; then
        mount -t tmpfs -o size=512m tmpfs /mnt
        for path in /*; do
            test "$path" = /mnt || cp -a "$path" /mnt/
        done
        exec switch_root /mnt /recovery-init switched
    fi
    mount -t devtmpfs devtmpfs /dev
    mount -t proc proc /proc
    mount -t sysfs sysfs /sys
    exec </dev/ttyS0 >/dev/ttyS0 2>&1
    stty -echo
    test "$(ls /sys/class/net)" = lo
    mkdir /scratch
    if test -f /reboot.sh; then
        mount -t ext4 /dev/vda /scratch
        chmod 0700 /scratch
        if test -x /gocryptfs; then
            chmod 0666 /dev/fuse
            chmod 4755 /usr/bin/fusermount3
            ln -sf /proc/mounts /etc/mtab
        fi
        if test -b /dev/vdb; then
            size=$(tr ' ' '\n' < /proc/cmdline | sed -n 's/^ompsize=//p')
            pin=$(tr ' ' '\n' < /proc/cmdline | sed -n 's/^ompsha=//p')
            # Batch virtio requests rather than feeding head tiny block reads.
            dd if=/dev/vdb bs=1M | head -c "$size" > /scratch/omp
            test "$(sha256sum < /scratch/omp | cut -d ' ' -f1)" = "$pin"
            chmod 0500 /scratch/omp
            chown dev:dev /scratch/omp
        fi
        if test -x /usr/bin/bwrap; then
            # Keep the Alpine guest's musl library in /lib. The sandbox
            # mounts /usr/lib, where Bash needs the glibc build instead.
            mv /usr/lib/libncursesw.so.6* /lib/
            mv /usr/lib64/libncursesw.so.6 /usr/lib/
            mount -t cgroup2 none /sys/fs/cgroup
            mkdir -p /dev/pts
            mount -t devpts -o mode=0620,ptmxmode=0666 devpts /dev/pts
            group=/sys/fs/cgroup/operator
            mkdir "$group"
            chown dev:dev "$group" "$group/cgroup.procs" "$group/cgroup.threads"
            echo $$ > "$group/cgroup.procs"
        fi
        /ldconfig -X -i -f /dev/null /lab
    else
        for disk in /sys/block/*; do test ! -e "$disk/device"; done
        # Keep cold staging separate from the initramfs containing the
        # encrypted archive. The normal 256 MiB Bay reserve still applies.
        mount -t tmpfs -o size=768m,mode=0700 tmpfs /scratch
    fi
    chown dev:dev /scratch
    cd /scratch
    echo "BAY boot $(cat /proc/sys/kernel/random/boot_id) $(uname -r)"
    su -s /bin/sh dev -c 'exec /recovery-init'
    if test -f /reboot.sh; then
        cd /
        umount /scratch
    fi
    echo BAY done
    exit 0
fi

export HOME=/scratch BAY_HOME=/scratch/state LC_ALL=C GIT_OPTIONAL_LOCKS=0
bay() { LD_LIBRARY_PATH=/lab /bay "$@"; }
report() {
    name=$1; shift
    result=$("$@" | tr -d '\n')
    # A concurrently attached client can leave an unterminated OSC title
    # on this serial line. Frame each record after computing the payload.
    printf '\nBAY %s %s\n' "$name" "$result"
}

# Compute independently of both Bay and the host Python walker. The synthetic
# paths/links contain no tabs or newlines. Include root and empty directories.
inventory() (
    cd "$1"
    find . -print | sort | while IFS= read -r path; do
        if test -L "$path"; then
            value=$(readlink "$path")
        elif test -f "$path"; then
            value=$(sha256sum < "$path" | cut -d ' ' -f1)
        else
            test -d "$path"
            value=
        fi
        printf '%s\t%s\t%s\n' "$(stat -c %f "$path")" "$path" "$value"
    done | sha256sum | cut -d ' ' -f1
)

if test -f /reboot.sh; then
    if test -x /gocryptfs; then
        export BAY_HOME=/scratch/state.bay-vault
        echo BAY unlock
        IFS= read -r pass
        if grep -qw baycycle=seed /proc/cmdline; then
            mkdir -m 700 "$BAY_HOME" "$BAY_HOME.cipher"
            printf '%s\n' "$pass" | LD_LIBRARY_PATH=/lab /gocryptfs -q -init "$BAY_HOME.cipher"
        fi
        if bay init 2>/dev/null; then exit 1; fi
        printf '%s\n' "$pass" | LD_LIBRARY_PATH=/lab /gocryptfs -fg -q "$BAY_HOME.cipher" "$BAY_HOME" &
        provider=$!
        unset pass
        for attempt in $(seq 1 100); do
            kill -0 "$provider"
            if grep -q " $BAY_HOME fuse.gocryptfs " /proc/mounts; then break; fi
            sleep 0.05
        done
        if grep -qw baycycle=seed /proc/cmdline; then
            bay init --encrypted >/dev/null
        fi
        bay registry storage | grep -q '"fuse.gocryptfs"'
        echo BAY storage encrypted
    fi
    . /reboot.sh
    if test -x /gocryptfs; then
        fusermount3 -u "$BAY_HOME"
        wait "$provider"
        if bay owner 2>/dev/null; then exit 1; fi
    fi
    exit 0
fi

# The right key isn't present even in the boot image. Request it only after
# seeing an authentication failure (not a syntax or permissions error).
bay keygen wrong
if bay import --key wrong --out rejected /backup.bay 2>error; then exit 1; fi
grep -q 'archive authentication failed' error
test ! -e rejected
test ! -e "$BAY_HOME"
echo BAY key
IFS= read -r encoded
printf '%s' "$encoded" | base64 -d > key
unset encoded
report verified bay verify --key key /backup.bay
bay import --key key --out extracted /backup.bay
test ! -e "$BAY_HOME"
test ! -e extracted/broker.json
for tree in project home history; do report "import-$tree" inventory "extracted/$tree"; done
rm -rf extracted

report owner bay init
fork() { bay fork recovered --key key /backup.bay "$@"; }
report preview fork -n
IFS= read -r approval
id=$(fork --confirm "$approval")
report plan bay plan --id "$id"
report entry bay entry status --id "$id"
report grants bay policy list --id "$id"
report beginning bay checkpoint list --id "$id"
ws="$BAY_HOME/workspaces/$id"
test ! -e "$ws/broker.json"
for tree in project home; do report "fork-$tree" inventory "$ws/$tree"; done
if grep -qw baysession=1 /proc/cmdline; then
    read -r point image
    if test "$image" = none; then
        test ! -e "$ws/home/.omp"
        prior_notes=$(find "$ws/home/.bay/recovered-notes" -mindepth 1 -print)
        test -z "$prior_notes"
    fi
    verify_session() { bay checkpoint verify "$point" --id "$id" --ancestry --key "$1"; }
    if verify_session "$PWD/key" >unexpected 2>error; then exit 1; else test "$?" = 1; fi
    test ! -s unexpected
    grep -q 'archive authentication failed' error
    rm key
    report before-session inventory "$ws/home"
    if test "$image" != none; then
        # Full D4 backup: withhold the warm state after inventory, before
        # the host sends the conversation key. Keep the private note.
        test -f "$ws/home/.omp/agent/blobs/$image"
        mv "$ws/home/.omp" withheld
        test ! -e "$ws/home/.omp"
    fi
    note=$(sha256sum "$ws/home/private-note")
    echo BAY session-key
    IFS= read -r encoded
    printf '%s' "$encoded" | base64 -d > conversation
    unset encoded
    report checked verify_session "$PWD/conversation"
    restore_session() {
        bay restore "$point" --id "$id" --ancestry --session-only --key "$PWD/conversation" "$@"
    }
    unchanged() {
        bay ancestry --id "$id" --verify >/dev/null
        bay checkpoint verify --all --id "$id" >/dev/null
        verify_session "$PWD/conversation" >/dev/null
        report "$1-ancestry" bay ancestry --id "$id"
        report "$1-history" bay checkpoint list --id "$id"
        report "$1-project" inventory "$ws/project"
        report "$1-entry" bay entry status --id "$id"
    }
    report session-plan restore_session -n
    read -r approval fresh
    report session-result restore_session --confirm "$approval"
    set -- "$ws/home/.omp/agent/sessions/"*/*"$fresh".jsonl
    test "$#" = 1
    test -f "$1"
    printf 'BAY session-sha %s\n' "$(sha256sum < "$1" | cut -d ' ' -f1)"
    report session-side inventory "${1%.jsonl}"
    test "$(sha256sum "$ws/home/private-note")" = "$note"
    recovered_note="$ws/home/.bay/recovered-notes/$fresh"
    test -f "$recovered_note"
    if test "$image" != none; then
        test "$(sha256sum < "$recovered_note")" = "$(sha256sum < "$ws/home/private-note")"
        printf 'BAY session-image %s\n' "$(sha256sum < "$ws/home/.omp/agent/blobs/$image" | cut -d ' ' -f1)"
    else
        printf 'BAY session-note %s\n' "$(sha256sum < "$recovered_note" | cut -d ' ' -f1)"
    fi
    unchanged after
    before=$(inventory "$ws/home")
    if restore_session --confirm "$approval" >unexpected 2>error; then exit 1; else test "$?" = 1; fi
    test ! -s unexpected
    grep -q 'import requires a fresh, unselected native conversation ID' error
    test "$before" = "$(inventory "$ws/home")"
    unchanged replay
    rm conversation
    echo BAY session-replay-denied
    exit 0
fi
rm key
(
    cd "$ws/project"
    git fsck --full --no-progress
    test "$(git show HEAD:tracked)" = committed
    test "$(git show :tracked)" = staged
    test "$(cat tracked)" = latest
    git check-ignore -q ignored
    git status --porcelain=v1 | grep -qx 'MM tracked'
)
report ancestry bay ancestry --id "$id"
IFS= read -r points
for point in $points; do
    mkdir "$point"
    bay ancestry --id "$id" "$point" --out "$PWD/$point"
    report "$point" inventory "$point"
done
IFS= read -r hosts
for point in $hosts; do
    mkdir "host-$point"
    if [ ! -d "$point" ]; then
        if bay ancestry --id "$id" "$point" --out "$PWD/host-$point" >unexpected 2>error; then exit 1; fi
        test ! -s unexpected
        grep -q 'no workspace component' error
    fi
    bay ancestry --id "$id" "$point" --out "$PWD/host-$point" --host
    report "host-$point" inventory "host-$point"
done
report receipts bay ancestry --id "$id" --receipts
IFS= read -r receipt
mkdir preimage
bay ancestry --id "$id" "$receipt" --out "$PWD/preimage" --receipt
report preimage inventory preimage
if bay restore --id "$id" --undo "$receipt" -n >unexpected 2>error; then exit 1; fi
test ! -s unexpected
test ! -e "$ws/project/before-restore"
test ! -e "$ws/project/host-only"
if bay apply --id "$id" -n >unexpected 2>error; then exit 1; fi
test ! -s unexpected
report private-after-extraction inventory "$ws/project"

# The restored workspace starts unpaired. Exchange public identities after
# checking recovery, and exercise each step in a new CLI process.
report identity bay peer identity --id "$id"
read -r remote pin
cat >> "$ws/bay.toml" <<EOF
[peers]
direction="in"
[[peers.channels]]
peer="$remote"
peer_key="$pin"
channel="work"
direction="in"
type="status.v1"
review="automatic"
max_bytes=1024
ttl_seconds=120
EOF
approval=$(bay config refresh --id "$id" -n | sed -n 's/^Review ID: //p')
test -n "$approval"
bay config refresh --id "$id" --confirm "$approval"
report request bay peer request "$remote" work --id "$id"
IFS= read -r response
printf '%s\n' "$response" > packet
accept() {
    # The virtual RTC has second resolution. A host observation can lie in
    # the guest's next second; keep the controller's future-time check intact.
    observed=$(sed -n 's/.*"observed":\([0-9]*\).*/\1/p' packet)
    lead=$((observed - $(date +%s)))
    test "$lead" -le 1
    if test "$lead" = 1; then sleep 1; fi
    report accepted bay peer accept "$remote" work --id "$id" <packet
}
accept
if bay peer accept "$remote" work --id "$id" <packet >duplicate 2>error; then exit 1; fi
test ! -s duplicate
grep -q 'already consumed' error
echo BAY replay-denied
report receipt bay peer receipt "$remote" work --id "$id" <packet
for expected in clean unknown; do
    report request bay peer request "$remote" work --id "$id"
    IFS= read -r response
    printf '%s\n' "$response" > packet
    accept
done
