# Run only inside the selected sandbox or guest. Never fetch or run a clean filter.
set -eu
if [ ! -e .git ] && [ ! -L .git ]; then
    printf none
    exit 0
fi
export GIT_OPTIONAL_LOCKS=0 GIT_NO_LAZY_FETCH=1 GIT_ALLOW_PROTOCOL= GIT_TERMINAL_PROMPT=0
ro() { git -c core.hooksPath=/dev/null -c core.fsmonitor=false "$@"; }
if ro config --get-regexp '^filter\..*\.(clean|process)$' >/dev/null; then
    exit 1
else
    [ "$?" = 1 ] || exit 1
fi
# Nested repositories require a distinct filter/config review. Do not silently
# exclude them or let a parent report an empty diff for a dirty submodule.
{ ro ls-files --stage && printf 'done\n'; } | awk '/^160000 / { submodule=1 } END { exit (submodule || $0 != "done") }'
ro status --porcelain=v2 -z --branch --ahead-behind --untracked-files=all --renames --ignore-submodules=none
printf '\0'
ro rev-parse --is-shallow-repository
ro config -z --get-regexp '^(remote\..*\.(url|pushurl)|branch\..*\.remote)$' || [ "$?" = 1 ]
printf '\0'
