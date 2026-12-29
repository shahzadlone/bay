# Run only inside the selected sandbox or guest. Never fetch or run a clean filter.
set -eu
if [ ! -e .git ] && [ ! -L .git ]; then
    printf none
    exit 0
fi
export GIT_OPTIONAL_LOCKS=0 GIT_NO_LAZY_FETCH=1 GIT_ALLOW_PROTOCOL= GIT_TERMINAL_PROMPT=0
# Match WIP and clone verification: local replacement refs do not travel
# with the commits being compared to the recorded upstream.
export GIT_NO_REPLACE_OBJECTS=1
ro() { git -c core.hooksPath=/dev/null -c core.fsmonitor=false "$@"; }
# A copied .git/config may still select a different checkout. Do not
# describe that tree as this project. Preserve trailing newlines in names.
root=$(ro rev-parse --show-toplevel && printf .)
here=$(pwd -P && printf .)
[ "$root" = "$here" ] || exit 1
if ro config --get-regexp '^filter\..*\.(clean|process)$' >/dev/null; then
    exit 1
else
    [ "$?" = 1 ] || exit 1
fi
# Nested repositories require a distinct filter/config review. Do not silently
# exclude them or let a parent report an empty diff for a dirty submodule.
# Lowercase tags mark assume-unchanged; S marks skip-worktree. Neither
# permits a claim about every tracked file, even when status is empty.
{ ro ls-files -v --stage && printf 'done\n'; } |
    awk '/^[a-zS] / || /^. 160000 / { incomplete=1 } END { exit (incomplete || $0 != "done") }'
# Git can return success despite an unreadable directory. Keep stderr out
# of the protocol and require a complete, warning-free traversal.
# Copied checkouts may still assume a case-folding or modeless filesystem.
# Re-enumerate names rather than trusting a cache built under those rules.
{
    { ro -c core.fileMode=true -c core.ignoreCase=false -c core.untrackedCache=false \
        -c core.symlinks=true -c core.trustctime=true -c core.checkStat=default \
        status --porcelain=v2 -z --branch --ahead-behind --untracked-files=all --renames --ignore-submodules=none 2>&1 >&3 && printf 'done\n'; } |
        awk 'END { exit (NR != 1 || $0 != "done") }'
} 3>&1
printf '\0'
ro rev-parse --is-shallow-repository
ro config -z --get-regexp '^(remote\..*\.(url|pushurl)|branch\..*\.remote)$' || [ "$?" = 1 ]
printf '\0'
