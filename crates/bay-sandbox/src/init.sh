# Trusted PID 1. The kernel tears down this PID namespace, including detached
# children and the relay, when this process exits. Never exec user code here.
guard=$1
handshake=$2
shift 2
# Bubblewrap sets PDEATHSIG after setup. Also reject a monitor which died
# during setup, before that signal was armed. A dead pidfd is readable.
[[ $BASHPID == 1 && -e /proc/self/fd/$guard ]] || exit 125
if read -r -u "$guard" -t 0; then exit 125; fi
exec {guard}<&-
umask 077
cd -Pe -- "$PWD"
[[ $PWD == /work/repo || $PWD == /work/repo/* ]] || exit 125

if [[ -n ${BAY_BROKER_URL-} ]]; then
    # A closed listener can leave a valid socket inode behind.
    /usr/bin/timeout 2 /opt/bay/libexec/relay -u /dev/null UNIX-CONNECT:/run/bay/model.sock
    (
        if [[ $handshake != -1 ]]; then exec {handshake}>&-; fi
        exec /opt/bay/libexec/relay TCP4-LISTEN:48891,bind=127.0.0.1,fork,max-children=32 UNIX-CONNECT:/run/bay/model.sock
    ) </dev/null &
    relay=$!
    # Wait for LISTEN in this otherwise empty network namespace without
    # opening a spurious connection to the broker or consuming a request.
    ready() {
        local index address remote state fields
        while read -r index address remote state fields; do
            if [[ $address == 0100007F:BEFB && $state == 0A ]]; then return 0; fi
        done </proc/net/tcp
        return 1
    }
    for ((i=0; i<100; i++)); do
        kill -0 "$relay" || exit 125
        if ready; then break; fi
        /usr/bin/sleep 0.01
    done
    if (( i == 100 )); then echo 'Bay broker relay unavailable' >&2; exit 125; fi
fi

if [[ $handshake != -1 ]]; then
    selected=$(type -P -- "$1") || exit 127
    [[ -f $selected && -x $selected ]] || exit 126
    printf 1 >&"$handshake"
    exec {handshake}>&-
fi

# Keep the supervisor separate even for shell builtins and a final command.
( exec -- "$@" )
exit $?
