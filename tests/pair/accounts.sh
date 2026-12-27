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
case "$1" in
    prepare)
        /bay init >/dev/null
        mkdir original
        echo initial >original/note
        echo synthetic >sandbox-canary.txt
        workspace=$(/bay enroll separate --from "$HOME/original" --network off --quiesced --yes 2>review) || { tail -1 review >&2; exit 1; }
        echo "$workspace" >identity
        echo private >"$BAY_HOME/workspaces/$workspace/project/note"
        save "$workspace"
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
        for path in /accounts/operator/sandbox-canary.txt /accounts/operator/original/note \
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
        test "$(cat "$BAY_HOME/workspaces/$workspace/project/note")" = private
        verify "$workspace"
        ;;
esac
