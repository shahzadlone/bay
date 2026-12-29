# Invoked only inside Bay's read-only observer. No host Git, home, agents,
# route sockets or checkout writes. Git object IDs are the entire protocol.
set -euo pipefail
umask 077
export GIT_NO_REPLACE_OBJECTS=1 GIT_NO_LAZY_FETCH=1 GIT_ALLOW_PROTOCOL= GIT_LITERAL_PATHSPECS=1
export GIT_AUTHOR_NAME=Bay GIT_AUTHOR_EMAIL=bay@localhost GIT_COMMITTER_NAME=Bay GIT_COMMITTER_EMAIL=bay@localhost
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0
export GIT_DIR=/work/repo/.git GIT_WORK_TREE=/work/repo
for dir in .git .git/objects; do [[ -d $dir && ! -L $dir ]]; done
for file in .git/{shallow,commondir,index.lock,info/grafts,objects/info/alternates,objects/info/http-alternates}; do
    [[ ! -e $file && ! -L $file ]]
done
# Unsupported settings can redirect the checkout, omit files or silently
# transform working bytes. Do not activate filters or checkout helpers.
source_git() { git -c core.hooksPath=/dev/null -c core.fsmonitor=false "$@"; }
if source_git config --get-regexp '^(filter\.|include(if)?\.|core\.(worktree|excludesfile|attributesfile|sparsecheckout)|extensions\.(partialclone|worktreeconfig))' >/dev/null; then
    exit 1
else
    [[ $? == 1 ]]
fi
# Don't pass an untrusted bare repository or alternate working tree.
[[ $(source_git rev-parse --is-inside-work-tree) == true ]]
head=$(source_git rev-parse --verify 'HEAD^{commit}')
format=$(source_git rev-parse --show-object-format)
[[ $format == sha1 || $format == sha256 ]]
# Import membership, not stat-cache data. A removed-but-now-ignored file must
# stay private, while a force-added file is tracked even if ignored by name.
if ignore_case=$(source_git config --type=bool --get core.ignorecase); then
    [[ $ignore_case == true || $ignore_case == false ]]
else
    [[ $? == 1 ]]
    ignore_case=false
fi
source_git ls-files --stage -z >/tmp/membership
source_git ls-files -v --stage | awk '/^[a-zS] / || /^. 160000 / || /^. [0-9]+ [0-9a-f]+ [123]\t/ {bad=1} END {exit bad}'
unset GIT_DIR GIT_WORK_TREE
git init --template= --bare -q -b main --object-format="$format" /tmp/source
export GIT_DIR=/tmp/source GIT_WORK_TREE=/work/repo GIT_ALTERNATE_OBJECT_DIRECTORIES=/work/repo/.git/objects
if [[ -e .git/info/exclude || -L .git/info/exclude ]]; then
    [[ ! -L .git/info && ! -L .git/info/exclude && -f .git/info/exclude ]]
    mkdir -p /tmp/source/info
    cp .git/info/exclude /tmp/source/info/exclude
fi
git config core.ignorecase false
git update-index -z --index-info </tmp/membership
if [[ $ignore_case == true ]]; then
    # Refresh tracked paths by exact spelling, including force-added files.
    # Fold only ignore matching: an empty index keeps discovery from
    # conflating untracked names with differently cased tracked entries.
    git add -u 2>/tmp/warnings
    [[ ! -s /tmp/warnings ]]
    GIT_INDEX_FILE=/tmp/empty-index git -c core.ignorecase=true ls-files \
        --others --exclude-standard -z 2>/tmp/warnings >/tmp/visible
    [[ ! -s /tmp/warnings ]]
    git update-index --add -z --stdin </tmp/visible 2>/tmp/warnings
else
    git add -A 2>/tmp/warnings
fi
[[ ! -s /tmp/warnings ]]
git ls-files --stage | awk '/^160000 / {bad=1} END {exit bad}'
tree=$(git write-tree)
if [[ $1 == state ]]; then
    printf '%s %s\n' "$head" "$tree"
    exit 0
fi
[[ $head == "$2" && $tree == "$3" ]]
commit=$(git commit-tree "$tree" -p "$head" -m 'Bay workspace')
git update-ref refs/heads/main "$commit"
git bundle create /tmp/work.bundle HEAD refs/heads/main
# Re-import with no alternates: a thin bundle or missing history isn't a save.
unset GIT_DIR GIT_WORK_TREE GIT_ALTERNATE_OBJECT_DIRECTORIES
cd /tmp
git init --template= --bare -q -b main --object-format="$format" verify
cd verify
git bundle unbundle /tmp/work.bundle >/dev/null
git update-ref refs/heads/main "$commit"
git fsck --strict --no-progress >/dev/null
[[ $(git rev-parse 'HEAD^{tree}') == "$tree" && $(git rev-parse 'HEAD^') == "$head" ]]
stat -c %s /tmp/work.bundle
cat /tmp/work.bundle
