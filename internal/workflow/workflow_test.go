package workflow

import (
	"bytes"
	"encoding/pem"
	"fmt"
	"io"
	"net/http"
	"net/http/cgi"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
)

func TestScope(t *testing.T) {
	const url = "https://server.example/team/repo.git"
	const ref = "refs/heads/bay-wip/alpha/demo"
	if e := validateDestination("alpha", url, ref); e != nil {
		t.Fatal(e)
	}
	for _, u := range []string{"file:///tmp/repo.git", "https://t@server.example/repo.git", "https://server.example/r.git?token=x", "https://server.example/x/../r.git", "https://server.example/r%2fa.git", "ext::git helper", "http://server.example/r.git"} {
		if validateDestination("alpha", u, ref) == nil {
			t.Fatalf("accepted %q", u)
		}
	}
	for _, r := range []string{"refs/heads/main", "+" + ref, ref + ":main", "refs/heads/bay-wip/beta/demo", ref + "*"} {
		if validateDestination("alpha", url, r) == nil {
			t.Fatalf("accepted %q", r)
		}
	}
	for _, prefix := range []string{
		"refs/heads/main-", "refs/heads/bay-wip/beta/autosave-",
		"refs/heads/bay-wip/alpha/auto/*-", ref + ":main-", ref + strings.Repeat("x", 25) + "-",
	} {
		if validatePrefix("alpha", url, prefix) == nil {
			t.Fatalf("accepted autosave authority %q", prefix)
		}
	}
}
func TestReviewUntrustedTerminalBytes(t *testing.T) {
	var b bytes.Buffer
	if e := review(&b, bytes.NewReader([]byte("+\033]52;XYZ\a\r\\x1b\n"))); e != nil {
		t.Fatal(e)
	}
	if got := b.String(); got != "+\\x1b]52;XYZ\\x07\\x0d\\\\x1b\n" {
		t.Fatalf("unsafe or ambiguous preview %q", got)
	}
}
func TestPatchIdentity(t *testing.T) {
	dir := t.TempDir()
	sum, path, e := capture(dir, ".patch", patchLimit, func(w io.Writer) error { _, e := io.WriteString(w, "fixture patch"); return e })
	if e != nil {
		t.Fatal(e)
	}
	if e = os.WriteFile(path, []byte("different patch"), 0600); e != nil {
		t.Fatal(e)
	}
	if f, e := openPatch(dir, sum); e == nil {
		f.Close()
		t.Fatal("modified result still accepted as reviewed bytes")
	}
}

// Serve an actual disposable bare Git repository using smart HTTP over TLS. No external
// network, credentials, global configuration, or workstation Git repository is used.
func tlsGit(t *testing.T, dir string) (remote, ca, repo string, hits *atomic.Int64) {
	t.Helper()
	repo = filepath.Join(dir, "demo.git")
	if e := isolatedGit(dir, "", "init", "--bare", "--template=", repo); e != nil {
		t.Fatal(e)
	}
	if e := isolatedGit(repo, "", "config", "http.receivepack", "true"); e != nil {
		t.Fatal(e)
	}
	gitExec := exec.Command("/usr/bin/git", "--exec-path")
	gitExec.Env = []string{"PATH=/usr/bin:/bin", "HOME=" + dir, "GIT_CONFIG_NOSYSTEM=1", "GIT_CONFIG_GLOBAL=/dev/null"}
	raw, e := gitExec.Output()
	if e != nil {
		t.Fatal(e)
	}
	handler := &cgi.Handler{Path: filepath.Join(strings.TrimSpace(string(raw)), "git-http-backend"), Dir: dir, Env: []string{"GIT_PROJECT_ROOT=" + dir, "GIT_HTTP_EXPORT_ALL=1", "GIT_CONFIG_NOSYSTEM=1", "GIT_CONFIG_GLOBAL=/dev/null", "HOME=" + dir, "PATH=/usr/bin:/bin"}}
	hits = new(atomic.Int64)
	server := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hits.Add(1)
		user, password, basic := r.BasicAuth()
		if r.Header.Get("Authorization") != "Bearer fixture-only" && !(basic && user == "x-access-token" && password == "fixture-only") {
			http.Error(w, "not authorized", 403)
			return
		}
		if !(r.Method == "GET" && r.URL.Path == "/demo.git/info/refs" && r.URL.RawQuery == "service=git-receive-pack" || r.Method == "POST" && r.URL.Path == "/demo.git/git-receive-pack") {
			http.Error(w, "wrong operation", 403)
			return
		}
		handler.ServeHTTP(w, r)
	}))
	t.Cleanup(server.Close)
	ca = filepath.Join(dir, "test-ca.pem")
	if e = os.WriteFile(ca, pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: server.Certificate().Raw}), 0600); e != nil {
		t.Fatal(e)
	}
	return server.URL + "/demo.git", ca, repo, hits
}
func TestScopedHTTPSPush(t *testing.T) {
	dir := t.TempDir()
	remote, ca, dest, _ := tlsGit(t, dir)
	source := filepath.Join(dir, "source")
	if e := isolatedGit(dir, "", "init", "--template=", source); e != nil {
		t.Fatal(e)
	}
	for _, args := range [][]string{{"config", "user.name", "fixture"}, {"config", "user.email", "fixture@invalid"}, {"commit", "--allow-empty", "-m", "fixture"}} {
		if e := isolatedGit(source, "", args...); e != nil {
			t.Fatal(e)
		}
	}
	ref := "refs/heads/bay-wip/alpha/demo"
	push := func() error {
		return runGit(source, "https", ca, "Bearer fixture-only", nil, "push", "--no-verify", "--no-signed", remote, "HEAD:"+ref)
	}
	if e := push(); e != nil {
		t.Fatal(e)
	}
	if e := isolatedGit(dest, "", "rev-parse", "--verify", ref); e != nil {
		t.Fatal(e)
	}
	if e := isolatedGit(source, "", "commit", "--amend", "--allow-empty", "-m", "different root"); e != nil {
		t.Fatal(e)
	}
	if e := push(); e == nil {
		t.Fatal("non-fast-forward push replaced published WIP")
	}
	cmd := exec.Command("/usr/bin/git", "for-each-ref", "--format=%(refname)")
	cmd.Dir = dest
	cmd.Env = []string{"GIT_CONFIG_GLOBAL=/dev/null", "GIT_CONFIG_NOSYSTEM=1", "HOME=" + dir, "PATH=/usr/bin:/bin"}
	v, e := cmd.Output()
	if e != nil || string(v) != fmt.Sprintln(ref) {
		t.Fatalf("unexpected refs: %q (%v)", v, e)
	}
}
