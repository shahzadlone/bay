# Sourced by the unprivileged operator in /scratch on a disposable ext4 disk.
phase=$(cat /proc/cmdline | tr ' ' '\n' | sed -n 's/^baycycle=//p')
stop_policy=$(cat /proc/cmdline | tr ' ' '\n' | sed -n 's/^baystop=//p')
case "$phase" in
    seed)
        test ! -e "$BAY_HOME"
        bay init > owner
        case "$stop_policy" in
            manual|explicit) printf '[checkpoints]\nfrequency="manual"\n' > "$BAY_HOME/defaults.toml";;
        esac
        mkdir original
        (
            cd original
            git init -q -b main --template=
            echo committed > tracked
            echo ignored > .gitignore
            git add .
            git -c user.name=Fixture -c user.email=fixture@example.invalid commit -qm seed
        )
        report source inventory original
        set -- durable --from "$PWD/original" --network off --quiesced --yes
        if test -n "$stop_policy"; then
            set -- "$@" --entry exec -- /usr/bin/bash -ec '
                test "$PWD" = /work/repo && test "$HOME" = /home/dev
                test ! -e /scratch/state
                printf B 1<>active
                printf B 1<>"$HOME/active"
                exec sleep 60
            '
        fi
        bay enroll "$@" > id
        ;;
    cut|resume) test -s id;;
    *) exit 1;;
esac
id=$(cat id)
ws="$BAY_HOME/workspaces/$id"
project="$ws/project"
checkpoint() { bay checkpoint --id "$id" "$@"; }
state() {
    report original inventory original
    report plan bay plan --id "$id"
    report points checkpoint list
    report project inventory "$project"
    report home inventory "$ws/home"
    report history inventory "$ws/history"
    for point in origin $(cat saves); do
        checkpoint verify "$point" >/dev/null
        checkpoint extract "$point" --out "$PWD/review-$phase-$1-$point" >/dev/null
        report "tree-$point" inventory "review-$phase-$1-$point"
    done
    test "$(cat original/tracked)" = committed
    test "$(git -C "$project" show HEAD:tracked)" = committed
    test "$(git -C "$project" show :tracked)" = "stage-$1"
    test "$(cat "$project/tracked")" = "latest-$1"
    test "$(cat "$project/ignored")" = "ignored-$1"
    test "$(cat "$project/untracked")" = "untracked-$1"
    test "$(cat "$ws/home/note")" = "note-$1"
}
case "$phase" in
    cut) state seed;;
    resume)
        if test -n "$stop_policy"; then
            test ! -e "$ws/scope" && test ! -e "$ws/control.sock" || exit 1
            if test "$stop_policy" != manual; then
                stop_id=$(checkpoint list --cause stop | sed -n 's/^ *"id": "\([^"]*\)",$/\1/p')
                test -n "$stop_id"
                echo "$stop_id" >> saves
            fi
        fi
        if grep -qw baywriter=1 /proc/cmdline; then
            test -f "$ws/scope"
            prior=$(inventory "$ws")
            report stale bay plan --id "$id"
            test "$(inventory "$ws")" = "$prior"
            checkpoint verify origin >/dev/null
            test ! -e "$ws/scope"
            reconciled=$(inventory "$ws")
            checkpoint verify origin >/dev/null
            test "$(inventory "$ws")" = "$reconciled"
            test "$(cat "$project/active")" = newer-than-checkpoint
            test "$(cat "$ws/home/active")" = private-writer
        fi
        state cut
        if test -n "$stop_policy"; then
            test "$(cat "$project/active")" = B
            test "$(cat "$ws/home/active")" = B
            bay exec "$id" -- /usr/bin/bash -ec 'test "$(<active)" = B && test "$(<"$HOME"/active)" = B'
        fi
        if grep -qw baywriter=1 /proc/cmdline; then
            bay exec "$id" -- /usr/bin/bash -ec 'test "$(<active)" = newer-than-checkpoint && test "$(<"$HOME"/active)" = private-writer'
        fi
        exit 0;;
esac
echo "saved-$phase" > "$project/tracked"
report saved inventory "$project"
checkpoint --label "$phase" >> saves
echo "stage-$phase" > "$project/tracked"
git -C "$project" add tracked
echo "latest-$phase" > "$project/tracked"
echo "ignored-$phase" > "$project/ignored"
echo "untracked-$phase" > "$project/untracked"
echo "note-$phase" > "$ws/home/note"
state "$phase"
sync
if test "$phase" = cut; then
    if test -n "$stop_policy"; then
        printf A > "$project/active"
        printf A > "$ws/home/active"
        sync
        # Keep the attached client on the guest serial terminal. The sandbox
        # dirties both files, then waits without requesting any disk flush.
        exec 4<&0
        bay open "$id" <&4 &
        client=$!
        exec 4<&-
        for i in $(seq 1 100); do
            kill -0 "$client"
            if test "$(cat "$ws/home/active")" = B; then break; fi
            sleep 0.05
        done
        test "$(cat "$project/active")" = B
        test "$(cat "$ws/home/active")" = B
        bay terminals --id "$id" | grep -q '"writer":true'
        report active-project inventory "$project"
        report active-home inventory "$ws/home"
        grep -qx 'populated 1' "$(cat "$ws/scope")/cgroup.events"
        kill -0 "$client"
        if test "$stop_policy" = explicit; then
            reply=$(bay stop "$id" --checkpoint)
        else
            reply=$(bay stop "$id")
        fi
    elif grep -qw baywriter=1 /proc/cmdline; then
        inflight=0
        if grep -qw bayinflight=1 /proc/cmdline; then
            inflight=1
            mkfifo "$project/.release-writer"
        fi
        bay exec "$id" -- /usr/bin/bash -ec '
            test "$PWD" = /work/repo && test "$HOME" = /home/dev
            test ! -e /scratch/state
            echo newer-than-checkpoint > active
            if [[ $1 = 1 ]]; then
                exec 3<>.release-writer
                printf A > inflight
            fi
            echo private-writer > "$HOME/active"
            sync
            if [[ $1 = 1 ]]; then
                # The trusted guest records both synced roots before release.
                read -r -t 20 cue <&3
                [[ $cue = go ]]
                exec 3>&-
                printf B 1<>inflight
            fi
            exec sleep 60
        ' writer "$inflight" &
        writer=$!
        for i in $(seq 1 100); do
            kill -0 "$writer"
            if test -s "$ws/home/active"; then break; fi
            sleep 0.05
        done
        test -s "$ws/home/active" && test -s "$project/active"
        if test "$inflight" = 1; then
            exec 3<>"$project/.release-writer"
            rm "$project/.release-writer"
        fi
        sync
        report active-project inventory "$project"
        report active-home inventory "$ws/home"
        if test "$inflight" = 1; then
            test "$(cat "$project/inflight")" = A
            echo go >&3
            exec 3>&-
            for i in $(seq 1 100); do
                kill -0 "$writer"
                if test "$(cat "$project/inflight")" = B; then break; fi
                sleep 0.05
            done
            test "$(cat "$project/inflight")" = B
        fi
        test -s "$ws/scope"
        grep -qx 'populated 1' "$(cat "$ws/scope")/cgroup.events"
        kill -0 "$writer"
    fi
    if grep -qw bayinflight=1 /proc/cmdline; then
        report unsynced-project inventory "$project"
    else
        echo "BAY durable ${reply:-}"
    fi
    # No unmount. The host must terminate this QEMU instance, not the guest shell.
    sleep 60
    exit 1
fi
