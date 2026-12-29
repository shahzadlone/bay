# Runs after pinning HEAD in the private checkout sandbox, with set -eu.
export LC_ALL=C
/usr/bin/git -c core.hooksPath=/dev/null reset --hard HEAD
/usr/bin/git ls-tree -r -t -z --name-only HEAD >/tmp/expected
/usr/bin/find . -mindepth 1 -path ./.git -prune -o -printf '%P\0' >/tmp/actual
/usr/bin/sort -z -S 8M -o /tmp/expected /tmp/expected
/usr/bin/sort -z -S 8M -o /tmp/actual /tmp/actual
/usr/bin/cmp -s /tmp/expected /tmp/actual
