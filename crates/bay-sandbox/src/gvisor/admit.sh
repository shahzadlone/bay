# Check the Sentry's view before handing off the terminal or running any job.
[[ $BASHPID == 1 && $UID == 1000 && $EUID == 1000 && -f /proc/gvisor/kernel_is_gvisor ]] || exit 125
[[ ! -w / && ! -w /usr && -w /tmp && -w /run/user/1000 ]] || exit 125
caps= nnp= seccomp= loopback=
while read -r field value _; do
    case $field in
        CapEff:) caps=$value ;;
        NoNewPrivs:) nnp=$value ;;
        Seccomp:) seccomp=$value ;;
    esac
done </proc/self/status
[[ $caps == 0000000000000000 && $nnp == 1 && $seccomp == 2 ]] || exit 125
while read -r iface _; do
    case $iface in
        lo:) loopback=yes ;;
        *:) exit 125 ;;
    esac
done </proc/net/dev
[[ $loopback == yes ]] || exit 125
if [[ $1 != -1 ]]; then [[ -t 0 && -t 1 && -t 2 ]] || exit 125; fi
