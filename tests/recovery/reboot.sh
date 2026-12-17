# Sourced by the unprivileged operator in /scratch on a disposable ext4 disk.
phase=$(cat /proc/cmdline | tr ' ' '\n' | sed -n 's/^baycycle=//p')
case "$phase" in
    seed)
        test ! -e "$BAY_HOME"
        bay init > owner
        mkdir original
        (
            cd original
            git init -q -b main --template=
            echo committed > tracked
            echo ignored > .gitignore
            git add .
            git -c user.name=Fixture -c user.email=fixture@example.invalid commit -qm seed
        )
        bay enroll durable --from "$PWD/original" --network off --quiesced --yes > id
        ;;
    cut|resume) test -s id;;
    *) exit 1;;
esac
id=$(cat id)
ws="$BAY_HOME/workspaces/$id"
project="$ws/project"
checkpoint() { bay checkpoint --id "$id" "$@"; }
state() {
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
    resume) state cut; exit 0;;
esac
echo "stage-$phase" > "$project/tracked"
git -C "$project" add tracked
echo "saved-$phase" > "$project/tracked"
report saved inventory "$project"
checkpoint --label "$phase" >> saves
echo "latest-$phase" > "$project/tracked"
echo "ignored-$phase" > "$project/ignored"
echo "untracked-$phase" > "$project/untracked"
echo "note-$phase" > "$ws/home/note"
state "$phase"
sync
if test "$phase" = cut; then
    echo BAY durable
    # No unmount. The host must terminate this QEMU instance, not the guest shell.
    sleep 60
    exit 1
fi
