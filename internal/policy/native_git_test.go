package policy

import (
	"io"
	"net/http"
	"net/http/cgi"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

func testNativeGit(t *testing.T, root, id string, guest func(string) string) {
	t.Helper()
	d := t.TempDir()
	env := []string{"HOME=" + d, "XDG_CONFIG_HOME=" + d, "PATH=/usr/bin:/bin", "GIT_CONFIG_NOSYSTEM=1", "GIT_TERMINAL_PROMPT=0", "GIT_CONFIG_GLOBAL=/dev/null"}
	git := func(args ...string) string {
		t.Helper()
		cmd := exec.Command("/usr/bin/git", args...)
		cmd.Dir = d
		cmd.Env = env
		b, e := cmd.CombinedOutput()
		if e != nil {
			t.Fatalf("test git %v: %s", e, b)
		}
		return strings.TrimSpace(string(b))
	}
	git("init", "-q", "-b", "main", "--bare", "tiny.git")
	git("init", "-q", "-b", "main", "seed")
	if e := os.WriteFile(filepath.Join(d, "seed", "marker"), []byte("read-only probe\n"), 0600); e != nil {
		t.Fatal(e)
	}
	git("-C", "seed", "add", "marker")
	git("-C", "seed", "-c", "user.name=Test", "-c", "user.email=test@invalid.example", "commit", "-qm", "fixture")
	git("-C", "seed", "push", "-q", filepath.Join(d, "tiny.git"), "main")
	git("--git-dir=tiny.git", "config", "http.receivepack", "true")
	backend := &cgi.Handler{Path: filepath.Join(git("--exec-path"), "git-http-backend"), Dir: d, Env: append(env, "GIT_PROJECT_ROOT="+d, "GIT_HTTP_EXPORT_ALL=1"), Stderr: io.Discard}
	service := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer TEST-GIT" {
			http.Error(w, "missing credential", 403)
			return
		}
		backend.ServeHTTP(w, r)
	}))
	defer service.Close()
	for _, op := range []string{"fetch", "push"} {
		give(t, root, "Bearer TEST-GIT", "grant-git", "--url", service.URL+"/tiny.git", "--operation", op, "--ttl", "2m", "--header", "Authorization", "--credential-stdin", id, op)
	}
	const init = `export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null GIT_TERMINAL_PROMPT=0 HOME=/tmp; `
	if s := guest(init + `git clone -q http://127.0.0.1:48891/fetch/tiny.git /tmp/checkout && cat /tmp/checkout/marker`); s != "read-only probe" {
		t.Fatal("wrong clone contents")
	}
	if s := guest(init + `cd /tmp/checkout; git push -q origin HEAD:refs/heads/forbidden 2>/dev/null && printf leaked || printf denied`); s != "denied" {
		t.Fatal("fetch grant allowed push")
	}
	guest(init + `cd /tmp/checkout; echo update >> marker; git -c user.name=Test -c user.email=test@invalid.example commit -qam update; git push -q http://127.0.0.1:48891/push/tiny.git HEAD:refs/heads/probe`)
	if git("--git-dir=tiny.git", "show", "probe:marker") != "read-only probe\nupdate" {
		t.Fatal("push did not update approved repo")
	}
}
