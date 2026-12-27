#!/bin/sh
# Only inside the disposable guest. No host names, keys or login sessions.
set -eu
umask 077
export LD_LIBRARY_PATH=/lab LC_ALL=C
case "$1" in
    prepare|verify) account=operator; uid=1101;;
    separate) account=builder; uid=1102;;
    *) exit 1;;
esac
test "$(id -u)" = "$uid"
test "$(id -G)" = "$uid"
export HOME=/accounts/$account BAY_HOME=/accounts/$account-state
cd "$HOME"
verify() {
    point=$(cat point)
    test "${#point}" = 36
    case "$point" in *[!0-9a-f-]*) exit 1;; esac
    /bay checkpoint verify "$point" --id "$1" >/dev/null
    /bay checkpoint verify --all --id "$1" >/dev/null
}
save() {
    # The 128 MiB guest volume is below the low-space warning threshold.
    if /bay checkpoint --id "$1" >point 2>warning; then exit 1; fi
    grep -Fq 'checkpoint not saved' warning
    test ! -s point
    /bay checkpoint --save-anyway --id "$1" >point
    verify "$1"
}
# The guest operator owns the serial console. Keep it away from the
# other UID; the host supplies only the canned response and Ctrl-].
attach() {
    stty -g >cooked
    exec 4<&0
    /bay open "$workspace" <&4 &
    client=$!
    exec 4<&-
    for _ in $(seq 1 150); do
        kill -0 "$client"
        if test -s "$ws/home/primary" && /bay terminals --id "$workspace" >census &&
            grep -q '"writer":true' census && stty -g >current && ! cmp -s current cooked; then
            printf '\nACCOUNTS-%s\n' "$1"
            if test "$1" = REJOIN; then
                for _ in $(seq 1 150); do
                    kill -0 "$client"
                    if test "$(cat "$ws/project/note")" = resumed; then break; fi
                    sleep 0.05
                done
                test "$(cat "$ws/project/note")" = resumed
                printf '\nACCOUNTS-WRITTEN\n'
            fi
            wait "$client"
            stty -g >current
            cmp current cooked
            echo
            /bay terminals --id "$workspace" >census
            grep -q '"primary":true' census
            grep -q '"writer":false' census
            return
        fi
        sleep 0.05
    done
    exit 1
}
case "$1" in
    prepare)
        /bay init >/dev/null
        printf '[lifecycle]\non_empty="keep"\n' >"$BAY_HOME/defaults.toml"
        mkdir original
        echo initial >original/note
        echo synthetic >sandbox-canary.txt
        workspace=$(/bay enroll separate --from "$HOME/original" --network off --quiesced --yes \
            --entry exec -- /usr/bin/bash -ec '
                test "$PWD" = /work/repo
                test "$HOME" = /home/dev
                test ! -e /accounts
                test "$(<note)" = initial
                echo private >note
                echo home >"$HOME/private"
                launch="$EPOCHREALTIME-$RANDOM-$RANDOM"
                echo "$launch" >"$HOME/primary"
                read -r answer
                test "$answer" = resume
                echo "$launch" >"$HOME/resumed"
                echo resumed >note
                read -r unused
            ' 2>review) || { tail -1 review >&2; exit 1; }
        echo "$workspace" >identity
        ws=$BAY_HOME/workspaces/$workspace
        save "$workspace"
        attach DETACH
        # A PID is not unique across fresh Process namespaces. Preserve a
        # launch token outside the writable home before any possible reopen.
        cp "$ws/home/primary" expected
        test -s expected
        test "$(cat "$ws/project/note")" = private
        test ! -e "$ws/home/resumed"
        test -S "$ws/control.sock"
        cat "$ws/scope" >running
        /bay terminals --id "$workspace" >/dev/null
        ;;
    separate)
        # Positive control: the same executable and operations work here.
        /bay init >/dev/null
        own=$(/bay enroll separate --empty --network off --yes 2>review) || { tail -1 review >&2; exit 1; }
        save "$own"
        test "$own" != "$2"
        for path in /accounts/operator /accounts/operator-state; do
            test ! -x "$path" && test ! -w "$path" || exit 1
        done
        test ! -w /sys/fs/cgroup/owner/cgroup.procs
        for path in /accounts/operator/sandbox-canary.txt /accounts/operator/original/note \
            /accounts/operator-state/workspaces/"$2"/control.sock \
            /accounts/operator-state/workspaces/"$2"/home/private \
            /accounts/operator-state/workspaces/"$2"/project/note \
            /accounts/operator-state/workspaces/"$2"/history/index; do
            test ! -r "$path" && test ! -w "$path" || exit 1
        done
        export BAY_HOME=/accounts/operator-state
        status=0
        /bay checkpoint verify --all --id "$2" >result 2>error || status=$?
        test "$status" = 1
        test ! -s result
        grep -Fq 'expected an operator-owned private directory at "/accounts/operator-state"' error
        ;;
    verify)
        workspace=$(cat identity)
        test "$workspace" = "$2"
        test "$(cat sandbox-canary.txt)" = synthetic
        test "$(cat original/note)" = initial
        ws=$BAY_HOME/workspaces/$workspace
        test -S "$ws/control.sock"
        test "$(cat running)" = "$(cat "$ws/scope")"
        test ! -e "$ws/home/resumed"
        attach REJOIN
        test -s "$ws/home/resumed"
        cmp expected "$ws/home/resumed"
        reply=$(/bay stop "$workspace")
        stopped=${reply##* }
        test "${#stopped}" = 36
        case "$stopped" in *[!0-9a-f-]*) exit 1;; esac
        test ! -e "$ws/control.sock" && test ! -e "$ws/scope" || exit 1
        test "$(cat "$ws/project/note")" = resumed
        test "$(cat "$ws/home/private")" = home
        test "$(cat original/note)" = initial
        /bay checkpoint list --latest --id "$workspace" >latest
        grep -q '^ *"id": *"'"$stopped"'"' latest
        grep -q '"cause": *"stop"' latest
        grep -q '"reason": *"operator"' latest
        /bay checkpoint verify "$stopped" --id "$workspace" >/dev/null
        verify "$workspace"
        /bay exec "$workspace" -- /usr/bin/bash -ec '
            test "$(<note)" = resumed
            test "$(<"$HOME"/private)" = home
            echo "$EPOCHREALTIME-$RANDOM-$RANDOM" >"$HOME/fresh"
        '
        test -s "$ws/home/fresh"
        test "$(cat expected)" != "$(cat "$ws/home/fresh")"
        ;;
esac
