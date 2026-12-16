# Bubblewrap sets PDEATHSIG after setup. Also reject a monitor which died
# during setup, before that signal was armed. A dead pidfd is readable.
guard=$1
shift
[[ $BASHPID == 1 && -e /proc/self/fd/$guard ]] || exit 125
if read -r -u "$guard" -t 0; then exit 125; fi
exec {guard}<&-
