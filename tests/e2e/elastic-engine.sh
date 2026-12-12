#!/bin/sh
# Local distro packages only. The caller gives each pilot a new, private store.
set -eu
umask 077
store=$1; runtime=$2; shift 2
case "$store" in /*) ;; *) exit 2;; esac
[ "$store" = "$(realpath -e -- "$store")" ] && [ "$(stat -c '%u:%a' "$store")" = "$(id -u):700" ] || exit 2
case "$runtime" in crun|runsc) ;; *) exit 2;; esac
PATH=/usr/local/bin:/usr/bin:/bin; export PATH
oci=$(command -v "$runtime"); podman=$(command -v podman)
config="$store/home/.config"
mkdir -p "$config/containers" "$store/x" "$store/cache" "$store/data" "$store/t" "$store/hooks" "$store/networks"
# Prevent distro mounts.conf from automatically copying workstation subscriptions.
: > "$config/containers/mounts.conf"
: > "$config/containers/containers.conf"
case "$1" in run|create)
    action=$1; shift
    # The evaluation unit is the entire fleet, including helpers. Do not delegate
    # long-lived processes to another user-manager scope to get around its budget.
    parent=$(sed -n 's/^0:://p' /proc/self/cgroup)
    [ -n "$parent" ] && [ "$parent" != / ] || exit 2
    set -- "$action" --network=none --pull=never --cgroups=no-conmon --cgroup-parent="$parent" "$@";;
esac
exec env -i PATH="$PATH" HOME="$store/home" USER="$(id -un)" LOGNAME="$(id -un)" \
  XDG_RUNTIME_DIR="$store/x" XDG_CONFIG_HOME="$config" XDG_CACHE_HOME="$store/cache" \
  XDG_DATA_HOME="$store/data" TMPDIR="$store/t" REGISTRY_AUTH_FILE="$config/containers/auth.json" \
  CONTAINERS_CONF="$config/containers/containers.conf" \
  DBUS_SESSION_BUS_ADDRESS=unix:path=/dev/null DBUS_SYSTEM_BUS_ADDRESS=unix:path=/dev/null \
  "$podman" --root "$store/graph" --runroot "$store/run" --tmpdir "$store/x/libpod" \
  --storage-driver overlay --runtime "$oci" --cgroup-manager cgroupfs --events-backend file \
  --hooks-dir "$store/hooks" --network-config-dir "$store/networks" "$@"
