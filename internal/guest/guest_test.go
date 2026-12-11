package guest

import (
	"bytes"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

func TestVerifiedNativeHistory(t *testing.T) {
	d := t.TempDir()
	id := "33445566-0000-4000-a000-111111111111"
	p := filepath.Join(d, "date_"+id+".jsonl")
	write := func(who string) {
		t.Helper()
		if e := os.WriteFile(p, []byte(fmt.Sprintf("{\"type\":\"title\"}\n{\"type\":\"session\",\"id\":%q,\"cwd\":\"/work/repo\"}\n", who)), 0600); e != nil {
			t.Fatal(e)
		}
	}
	write(id)
	if got, e := history(d, id); e != nil || got != p {
		t.Fatalf("%s %v", got, e)
	}
	write("wrong")
	if _, e := history(d, id); e == nil {
		t.Fatal("accepted mismatched transcript")
	}
}
func TestScrubbedWorkerRoundTrip(t *testing.T) {
	d := t.TempDir()
	t.Setenv("HOME", d)
	t.Setenv("GIT_CONFIG_NOSYSTEM", "1")
	p := filepath.Join(d, "parent")
	w := filepath.Join(d, "worker")
	git := func(dir string, args ...string) string {
		t.Helper()
		c := exec.Command("git", args...)
		c.Dir = dir
		b, e := c.CombinedOutput()
		if e != nil {
			t.Fatalf("git %q: %v %s", args, e, b)
		}
		return strings.TrimSpace(string(b))
	}
	write := func(dir, n, v string) {
		t.Helper()
		if e := os.WriteFile(filepath.Join(dir, n), []byte(v), 0600); e != nil {
			t.Fatal(e)
		}
	}
	git(d, "init", "--initial-branch=main", p)
	write(p, "shared", "baseline\n")
	git(p, "add", ".")
	git(p, "-c", "user.name=Dev", "-c", "user.email=dev@localhost", "commit", "-m", "private parent history")
	write(p, "shared", "selected\n")
	write(p, "private", "do not disclose")
	var bundle, tree, patch bytes.Buffer
	selected := []string{"shared"}
	if e := transferAt(p, "worker-seed", selected, nil, &bundle); e != nil {
		t.Fatal(e)
	}
	if e := transferAt(p, "worker-tree", selected, nil, &tree); e != nil {
		t.Fatal(e)
	}
	write(d, "seed.bundle", bundle.String())
	git(d, "clone", filepath.Join(d, "seed.bundle"), w)
	head := git(w, "rev-parse", "HEAD")
	if got := git(w, "log", "--format=%s"); got != "Bay workspace" {
		t.Fatal(got)
	}
	if _, e := os.Stat(w + "/private"); !os.IsNotExist(e) {
		t.Fatal("private file disclosed")
	}
	b, e := os.ReadFile(w + "/shared")
	if e != nil || string(b) != "selected\n" {
		t.Fatal("missing selected work")
	}
	write(w, "shared", "result\x00\xff\n")
	if e := transferAt(w, "worker-patch", []string{head}, nil, &patch); e != nil {
		t.Fatal(e)
	}
	apply := func() error {
		return transferAt(p, "worker-apply", []string{strings.TrimSpace(tree.String()), "--", "shared"}, bytes.NewReader(patch.Bytes()), nil)
	}
	write(p, "shared", "independent work")
	if apply() == nil {
		t.Fatal("clobbered changed selected file")
	}
	write(p, "shared", "selected\n")
	if e := apply(); e != nil {
		t.Fatal(e)
	}
	b, e = os.ReadFile(p + "/shared")
	if e != nil || string(b) != "result\x00\xff\n" {
		t.Fatal("binary patch lost bytes")
	}
	if got := git(p, "show", ":shared"); got != "baseline" {
		t.Fatal("source index changed", got)
	}
}
