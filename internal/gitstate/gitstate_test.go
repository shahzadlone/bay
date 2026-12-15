package gitstate

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

type checkout struct {
	t         *testing.T
	dir, home string
}

func newCheckout(t *testing.T) checkout {
	r := checkout{t, t.TempDir(), t.TempDir()}
	r.git("init", "--initial-branch=main")
	return r
}

func (r checkout) run(argv ...string) ([]byte, error) {
	cmd := exec.Command(argv[0], argv[1:]...)
	cmd.Dir = r.dir
	cmd.Env = []string{"HOME=" + r.home, "PATH=" + os.Getenv("PATH"), "GIT_CONFIG_NOSYSTEM=1", "GIT_CONFIG_GLOBAL=/dev/null", "GIT_ALLOW_PROTOCOL=", "GIT_AUTHOR_NAME=Dev", "GIT_AUTHOR_EMAIL=dev@localhost", "GIT_COMMITTER_NAME=Dev", "GIT_COMMITTER_EMAIL=dev@localhost"}
	return cmd.Output()
}

func (r checkout) git(args ...string) string {
	r.t.Helper()
	b, err := r.run(append([]string{"git"}, args...)...)
	if err != nil {
		if e, ok := err.(*exec.ExitError); ok {
			r.t.Fatalf("git %q: %v: %s", args, err, e.Stderr)
		}
		r.t.Fatal(err)
	}
	return strings.TrimSpace(string(b))
}

func (r checkout) write(name, data string) {
	r.t.Helper()
	path := filepath.Join(r.dir, name)
	if err := os.MkdirAll(filepath.Dir(path), 0755); err != nil {
		r.t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(data), 0644); err != nil {
		r.t.Fatal(err)
	}
}

func (r checkout) want(want Snapshot) {
	r.t.Helper()
	if got := Probe(r.run); !got.Valid() || got != want {
		r.t.Fatalf("got %+v, want %+v", got, want)
	}
}

func TestRemoteTracking(t *testing.T) {
	r := newCheckout(t)
	r.want(Snapshot{Kind: "git", Tracking: "unborn"})
	r.git("commit", "--allow-empty", "-m", "base")
	r.git("remote", "add", "origin", "ssh://git@example.org/team/project.git")
	r.want(Snapshot{Kind: "git", Tracking: "no-upstream"})
	r.git("remote", "add", "mirror", "git@github.com:team/project.git")
	r.git("update-ref", "refs/remotes/origin/main", "HEAD")
	r.git("branch", "--set-upstream-to=origin/main", "main")
	r.git("config", "status.aheadBehind", "false")
	r.want(Snapshot{Kind: "github", Tracking: "tracked"})
	r.git("switch", "-c", "peer")
	r.git("commit", "--allow-empty", "-m", "upstream")
	r.git("update-ref", "refs/remotes/origin/main", "HEAD")
	r.git("switch", "main")
	r.want(Snapshot{Kind: "github", Tracking: "tracked", Behind: 1})
	r.git("commit", "--allow-empty", "-m", "mine")
	r.want(Snapshot{Kind: "github", Tracking: "tracked", Ahead: 1, Behind: 1})
	r.git("update-ref", "refs/remotes/origin/main", "HEAD^")
	r.want(Snapshot{Kind: "github", Tracking: "tracked", Ahead: 1})
	r.git("update-ref", "-d", "refs/remotes/origin/main")
	r.want(Snapshot{Kind: "github", Tracking: "unknown"})
	r.git("branch", "--set-upstream-to=peer", "main")
	r.want(Snapshot{Kind: "github", Tracking: "unknown"})
	r.git("switch", "--detach")
	r.want(Snapshot{Kind: "github", Tracking: "detached"})
}

func TestShallowHistoryDoesNotClaimSync(t *testing.T) {
	r := newCheckout(t)
	r.git("commit", "--allow-empty", "-m", "base")
	r.git("remote", "add", "origin", "https://github.com/team/project.git")
	r.git("update-ref", "refs/remotes/origin/main", "HEAD")
	r.git("branch", "--set-upstream-to=origin/main", "main")
	r.write(".git/shallow", r.git("rev-parse", "HEAD")+"\n")
	r.write("new", "work")
	r.want(Snapshot{Kind: "github", Tracking: "unknown", Dirty: 1})
}

func TestDirtyPaths(t *testing.T) {
	r := newCheckout(t)
	for _, name := range []string{"both", "unstaged", "removed", "recreated file", "? old\nname", ".gitignore"} {
		r.write(name, name+"\n")
	}
	r.write(".gitignore", "ignored\n")
	r.git("add", ".")
	r.git("commit", "-m", "base")
	r.git("config", "status.showUntrackedFiles", "no")
	r.git("config", "status.renames", "false")
	r.git("mv", "? old\nname", "new name")
	r.git("rm", "removed", "recreated file")
	r.write("recreated file", "replacement")
	r.write("added", "staged")
	r.write("both", "staged")
	r.git("add", "added", "both")
	r.write("both", "further changes")
	r.write("unstaged", "local")
	r.write("ignored", "ignore me")
	r.write("nested/one\nline", "one")
	r.write("nested/two", "two")
	r.want(Snapshot{Kind: "git", Tracking: "no-upstream", Dirty: 8})
}

func TestConflictCountsOnce(t *testing.T) {
	r := newCheckout(t)
	r.write("file", "common\n")
	r.git("add", "file")
	r.git("commit", "-m", "base")
	r.git("switch", "-c", "peer")
	r.write("file", "theirs\n")
	r.git("commit", "-am", "theirs")
	r.git("switch", "main")
	r.write("file", "ours\n")
	r.git("commit", "-am", "ours")
	if _, err := r.run("git", "merge", "peer"); err == nil || r.git("ls-files", "-u") == "" {
		t.Fatal("expected merge conflict")
	}
	r.want(Snapshot{Kind: "git", Tracking: "no-upstream", Dirty: 1})
}

func TestUntrustedCommandsDoNotRun(t *testing.T) {
	r := newCheckout(t)
	r.write(".gitattributes", "file filter=custom\n")
	r.write("file", "original")
	r.git("add", ".")
	r.git("commit", "-m", "base")
	r.write(".git/monitor", "#!/bin/sh\ntouch .git/executed\n")
	if err := os.Chmod(filepath.Join(r.dir, ".git/monitor"), 0755); err != nil {
		t.Fatal(err)
	}
	r.git("config", "core.fsmonitor", ".git/monitor")
	r.want(Snapshot{Kind: "git", Tracking: "no-upstream"})
	r.git("config", "filter.custom.clean", "touch .git/executed; cat")
	r.write("file", "changed")
	r.want(Snapshot{Kind: "unknown"})
	if _, err := os.Stat(filepath.Join(r.dir, ".git/executed")); !os.IsNotExist(err) {
		t.Fatal("executed a repo-configured command")
	}
}

func TestPopulatedSubmoduleIsNotReportedClean(t *testing.T) {
	r := newCheckout(t)
	r.git("commit", "--allow-empty", "-m", "base")
	r.git("update-index", "--add", "--cacheinfo", "160000,"+r.git("rev-parse", "HEAD")+",nested repo")
	r.git("commit", "-m", "add gitlink")
	r.git("init", "nested repo")
	r.want(Snapshot{Kind: "unknown"})
}

func TestNotRepositoryAndBrokenRepository(t *testing.T) {
	r := checkout{t, t.TempDir(), t.TempDir()}
	r.want(Snapshot{Kind: "none"})
	r.write(".git", "not a gitdir")
	r.want(Snapshot{Kind: "unknown"})
}

func TestGitHubRemote(t *testing.T) {
	for _, remote := range []string{"git@github.com:team/project.git", "github.com:team/project", "ssh://git@ssh.github.com:443/org/repo", "git://github.com/team/project", "https://GITHUB.com/team/project.git"} {
		if !IsGitHub(remote) {
			t.Errorf("missed %q", remote)
		}
	}
	for _, remote := range []string{"", "github.com", "file://github.com/team/repo", "https://github.com@evil.test/team/repo", "https://evil.test/github.com/team/project", "git@notgithub.com:team/repo", "git@github.com.example:team/repo", "./git@github.com:path"} {
		if IsGitHub(remote) {
			t.Errorf("misclassified %q", remote)
		}
	}
}

func TestInvalidCachedMetrics(t *testing.T) {
	for _, s := range []Snapshot{
		{}, {Kind: "none", Dirty: 1}, {Kind: "unknown", Tracking: "tracked"},
		{Kind: "github"}, {Kind: "github", Tracking: "tracked", Behind: -1},
		{Kind: "git", Tracking: "no-upstream", Ahead: 1}, {Kind: "git", Tracking: "detached", Dirty: -1},
	} {
		if s.Valid() {
			t.Errorf("accepted %+v", s)
		}
	}
}
