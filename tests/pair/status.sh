#!/bin/sh
# Run as the unprivileged operator, after both earlier fixtures have stopped.
set -eu -o pipefail
umask 077
export HOME=/status-home BAY_HOME=/status-home/status-state LC_ALL=C
bay() { LD_LIBRARY_PATH=/lab /bay "$@"; }
case "$1" in
    sender)   local_ip=192.0.2.1; remote_ip=192.0.2.2; direction=out; verb=serve-status;;
    receiver) local_ip=192.0.2.2; remote_ip=192.0.2.1; direction=in; verb=poll;;
    *) exit 1;;
esac

# Count IPv4 UDP sends independently of Bay. Neither enrollment, pairing nor
# refusal should trigger a dial. Check the actual socket before releasing poll.
sent() { awk '$1 == "Udp:" && $5 ~ /^[0-9]+$/ { print $5 }' /proc/net/snmp; }
# 44888 is AF58 in /proc/net/udp's local-address column.
bound() { grep -iq '^[[:space:]]*[0-9]*: [0-9a-f]*:AF58 ' /proc/net/udp; }
mkdir status-binding
cd status-binding
before=$(sent)
test -n "$before"
bay init >/dev/null
id=$(bay enroll "status-$1" --empty --network off --yes 2>../enroll) || { cat ../enroll >&2; exit 1; }
config=$BAY_HOME/workspaces/$id/bay.toml
cp "$config" ../unpaired
helpers=$BAY_HOME/helpers
mkdir -m 700 "$helpers"
for tool in pinc vera; do
    cp "/$tool" "$helpers/bay-$tool"
    chmod 0500 "$helpers/bay-$tool"
done
printf 'STATUS identity '
bay peer identity --id "$id" | tr -d '\n'
echo
read -r remote peer_key pinc_key
cat >>"$config" <<EOF
[peers]
direction="$direction"
[[peers.channels]]
peer="$remote"
peer_key="$peer_key"
channel="work"
direction="$direction"
type="status.v1"
review="automatic"
max_bytes=1024
ttl_seconds=120
[peers.channels.direct]
local="$local_ip:44888"
remote="$remote_ip:44888"
peer_node="$pinc_key"
pinc_sha256="$(sha256sum /pinc | cut -d ' ' -f1)"
vera_sha256="$(sha256sum /vera | cut -d ' ' -f1)"
EOF
approve() {
    approval=$(bay config refresh --id "$id" -n | sed -n 's/^Review ID: //p')
    test -n "$approval"
    bay config refresh --id "$id" --confirm "$approval" >/dev/null
}
exchange() { bay peer "$verb" "$remote" work --id "$id"; }
recover() { bay peer poll-receipt "$remote" work "$request" --id "$id"; }
pending() { bay peer requests "$remote" work --direct --id "$id"; }
refused() {
    if exchange >../output 2>../error; then exit 1; fi
    test ! -s ../output
    grep -q "$1" ../error || { cat ../error >&2; exit 1; }
    test "$(sent)" = "$before"
    if bound; then exit 1; fi
}
approve
test "$(sent)" = "$before"
if bound; then exit 1; fi

# Keep ownership and permissions correct, but substitute the other real binary.
mv "$helpers/bay-pinc" ../pinned
cp "$helpers/bay-vera" "$helpers/bay-pinc"
chmod 0500 "$helpers/bay-pinc"
refused 'pinned PINC or Vera helper refused'
mv -f ../pinned "$helpers/bay-pinc"
project="$BAY_HOME/workspaces/$id/project"
for observation in unknown clean dirty restored unsafe; do
    if test "$1" = sender; then
        case "$observation" in
            clean)
                git -C "$project" init -q -b main --template=
                echo baseline > "$project/tracked"
                git -C "$project" add tracked
                git -C "$project" -c user.name=Fixture -c user.email=git@example.invalid commit -qm seed
                ;;
            dirty)
                echo private-marker > "$project/private-marker"
                ;;
            restored)
                rm "$project/private-marker"
                ;;
            unsafe)
                git -C "$project" config filter.private-marker.clean cat
                ;;
        esac
        read -r signal
        test "$signal" = ready
        exchange </dev/null >/dev/null &
        server=$!
        until bound; do kill -0 "$server"; sleep 0.05; done
        echo STATUS listening
        wait "$server"
    else
        offline=$(sent)
        test "$(pending)" = '{"pending":[]}'
        prepared=$(bay peer prepare-poll "$remote" work --id "$id")
        test "$(bay peer prepare-poll "$remote" work --id "$id")" = "$prepared"
        test "$(pending)" = "{\"pending\":[$prepared]}"
        pin=$(printf '%s' "$prepared" | sed -n 's/.*"request":"\([^"]*\)".*/\1/p')
        test -n "$pin"
        if bay peer prepare-poll "$remote" work --id "$id" >/dev/full 2>../lost; then exit 1; fi
        grep -Fq "Poll question $pin saved" ../lost
        if bay peer request "$remote" work --resume "$pin" --id "$id" >../output 2>../error; then exit 1; fi
        test ! -s ../output
        if bay peer poll "$remote" work --request "$id" --id "$id" >../output 2>../error; then exit 1; fi
        test ! -s ../output
        test "$(sent)" = "$offline"
        echo STATUS ready
        read -r signal
        test "$signal" = listening
        if test "$observation" = dirty; then
            if exchange >/dev/full 2>../lost; then exit 1; fi
            request=$(sed -n 's/.*poll-receipt PEER_UUID CHANNEL \([0-9a-f-]*\) on this Bay.*/\1/p' ../lost)
            test -n "$request" || { cat ../lost >&2; exit 1; }
            receipt=$(recover)
        else
            receipt=$(bay peer poll "$remote" work --request "$pin" --id "$id")
            request=$(printf '%s' "$receipt" | sed -n 's/.*"request":"\([^"]*\)".*/\1/p')
        fi
        test "$request" = "$pin"
        offline=$(sent)
        if bay peer poll "$remote" work --request "$pin" --id "$id" >../output 2>../error; then exit 1; fi
        test ! -s ../output
        test "$(recover)" = "$receipt"
        test "$(pending)" = '{"pending":[]}'
        if bay peer poll-receipt "$remote" work "$id" --id "$id" >../output 2>../error; then exit 1; fi
        test ! -s ../output
        test "$(sent)" = "$offline"
        printf 'STATUS receipt %s\n' "$(printf '%s' "$receipt" | tr -d '\n')"
    fi
done
if bound; then exit 1; fi
test "$(sent)" -gt "$before"
if test "$1" = sender; then
    # No requester: a pause must close an already bound, waiting helper.
    exchange </dev/null >../waiting 2>../paused &
    server=$!
    until bound; do kill -0 "$server"; sleep 0.05; done
fi
bay peer pause --id "$id" >/dev/null
if test "$1" = sender; then
    if wait "$server"; then exit 1; fi
    grep -q 'communication paused' ../paused
    test ! -s ../waiting
    if bound; then exit 1; fi
fi
before=$(sent)
refused 'communication paused'
if bay peer unpause --id "$id" >../output 2>../error; then exit 1; fi
grep -q 'direction none' ../error
echo STATUS paused
cp ../unpaired "$config"
approve
bay peer unpause --id "$id" >/dev/null
refused 'not permitted'
if test "$1" = receiver; then
    if recover >../output 2>../error; then exit 1; fi
    test ! -s ../output
    test "$(sent)" = "$before"
fi
echo STATUS revoked
