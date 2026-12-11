package workflow

import (
	"crypto/sha256"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"

	"bay.local/bay/internal/core"
	"bay.local/bay/internal/msb"
	"bay.local/bay/internal/policy"
)

// Opt-in end-to-end demo. Runs the production CLI/helper in real VMs; no driver doubles.
func TestWorkflowVM(t *testing.T) {
	bin, image := os.Getenv("BAY_WORKFLOW_BIN"), os.Getenv("BAY_WORKFLOW_IMAGE")
	if bin == "" && image == "" {
		t.Skip("set BAY_WORKFLOW_BIN, BAY_WORKFLOW_IMAGE and BAY_MSB for the real KVM demo")
	}
	if !filepath.IsAbs(bin) || !filepath.IsAbs(image) || !filepath.IsAbs(os.Getenv("BAY_MSB")) {
		t.Fatal("use absolute paths for BAY_WORKFLOW_BIN, BAY_WORKFLOW_IMAGE and BAY_MSB")
	}
	root, e := os.MkdirTemp("", "wf-")
	if e != nil {
		t.Fatal(e)
	}
	home := filepath.Join(root, "h")
	if e = os.Mkdir(home, 0700); e != nil {
		t.Fatal(e)
	}
	s, e := core.Open(filepath.Join(root, "s"))
	if e != nil {
		t.Fatal(e)
	}
	d := &msb.Driver{Root: s.Root}
	t.Cleanup(func() {
		projects, e := s.List()
		if e != nil {
			t.Error(e)
			return
		}
		for _, p := range projects {
			if e = policy.Stop(s.Root, &p); e != nil {
				t.Error(e)
				return
			}
			state, e := d.State(p.VM)
			if e != nil {
				t.Error(e)
				return
			}
			if state == "running" {
				if e = d.Stop(p.VM); e != nil {
					t.Error(e)
					return
				}
			}
			if state != "missing" {
				if e = d.Remove(p.VM); e != nil {
					t.Error(e)
					return
				}
			}
		}
		alias, e := d.ShortAlias()
		if e != nil {
			t.Error(e)
			return
		}
		if e = os.Remove(filepath.Join(alias, "m")); e != nil {
			t.Error(e)
			return
		}
		if e = os.Remove(alias); e != nil {
			t.Error(e)
			return
		}
		if e = os.RemoveAll(root); e != nil {
			t.Error(e)
		}
	})
	env := []string{"PATH=/usr/bin:/bin", "TERM=xterm", "LANG=C.UTF-8", "HOME=" + home, "BAY_HOME=" + s.Root, "BAY_MSB=" + os.Getenv("BAY_MSB"), "GIT_CONFIG_NOSYSTEM=1", "GIT_CONFIG_GLOBAL=/dev/null"}
	if fw := os.Getenv("BAY_MSB_FIRMWARE"); fw != "" {
		env = append(env, "BAY_MSB_FIRMWARE="+fw)
	}
	run := func(expect bool, stdin string, args ...string) string {
		t.Helper()
		cmd := exec.Command(bin, args...)
		cmd.Dir = root
		cmd.Env = env
		cmd.Stdin = strings.NewReader(stdin)
		start := time.Now()
		raw, e := cmd.CombinedOutput()
		t.Logf("bay %s (%s)", args[0], time.Since(start).Round(time.Millisecond))
		if (e == nil) != expect {
			t.Fatalf("bay %s: unexpected status %v: %s", args[0], e, raw)
		}
		return strings.TrimSpace(string(raw))
	}
	bay := func(args ...string) string { return run(true, "", args...) }
	sh := func(id, script string) string { return bay("exec", id, "--", "sh", "-ec", "cd /work/repo\n"+script) }
	f, e := os.Open(image)
	if e != nil {
		t.Fatal(e)
	}
	h := sha256.New()
	_, e = io.Copy(h, f)
	f.Close()
	if e != nil {
		t.Fatal(e)
	}
	bay("image", "add", image)
	bay("enroll", "--image", fmt.Sprintf("%x", h.Sum(nil)), "--entry", "shell", "--network", "off", "--memory", "512", "parent")
	sh("parent", `git config user.name Fixture; git config user.email fixture@invalid
 printf historic > past; git add past; git commit -qm past; git rm -q past
 printf 'base\n' > tracked; printf 'ignored\n' > .gitignore; git add tracked .gitignore; git commit -qm current
 git notes add -m 'private note'; printf 'selected\n' > chosen; printf 'unselected\n' > notshared
 printf 'ignored\n' > ignored; printf 'home\n' > "$HOME/parent-only"`)
	hist := sh("parent", "git rev-parse HEAD^")
	if !oid(hist) {
		t.Fatal("invalid history fixture")
	}
	local := bay("checkpoint", "--id", "parent")
	m := regexp.MustCompile(`bundle=([^\n]+)`).FindStringSubmatch(local)
	if len(m) != 2 || !strings.Contains(local, "not published") {
		t.Fatal("missing local checkpoint receipt")
	}
	verify := filepath.Join(root, "verify.git")
	if e = isolatedGit(root, "", "init", "--bare", "--template=", verify); e != nil {
		t.Fatal(e)
	}
	if e = isolatedGit(verify, "file", "fetch", "--no-tags", m[1], "HEAD:refs/heads/checkpoint"); e != nil {
		t.Fatal(e)
	}
	for _, file := range []string{"notshared", "chosen", "tracked"} {
		if e = isolatedGit(verify, "", "cat-file", "-e", "checkpoint:"+file); e != nil {
			t.Fatalf("checkpoint missing %s", file)
		}
	}
	if isolatedGit(verify, "", "cat-file", "-e", "checkpoint:ignored") == nil {
		t.Fatal("checkpoint included ignored input")
	}
	remote, ca, dest, hits := tlsGit(t, root)
	ref := "refs/heads/bay-wip/parent/demo"
	push := []string{"checkpoint", "--id", "parent", "--push-url", remote, "--approve-ref", ref, "--ca-file", ca, "--bearer-stdin"}
	denial := run(false, "", push...)
	if !strings.Contains(denial, "strict-off") || !strings.Contains(denial, "local checkpoint") || hits.Load() != 0 {
		t.Fatal("strict-off did not deny before reading token/connecting or failed to retain local checkpoint")
	}
	bay("worker", "create", "--id", "child", "--parent", "parent", "--include", "chosen")
	sh("child", `test "$(git rev-list --all --count)" = 1; test -z "$(git notes list)"; test -z "$(git remote)"
 test ! -e "$HOME/parent-only"; test ! -e notshared; test ! -e ignored; test "$(cat chosen)" = selected
 ! git cat-file -e `+hist+` 2>/dev/null || exit 1
 printf 'worker\n' > tracked; printf '\000\001\377' > binary-file; printf 'no\n' > ignored`)
	returned := bay("worker", "result", "--id", "child")
	m = regexp.MustCompile(`patch_sha256=([a-f0-9]{64})`).FindStringSubmatch(returned)
	if len(m) != 2 {
		t.Fatal("missing sealed result")
	}
	sum := m[1]
	p, e := s.Load("child")
	if e != nil {
		t.Fatal(e)
	}
	state, e := d.State(p.VM)
	if e != nil || state != "missing" || p.Phase != "retired" || p.Network != "off" || p.Parent != "parent" || p.Applied != "" {
		t.Fatal("returned worker still live or privileged")
	}
	sh("parent", `test ! -e binary-file; test "$(cat tracked)" = base`)
	review := bay("worker", "review", "--id", "child", "--digest", sum)
	if !strings.Contains(review, "+worker") || !strings.Contains(review, "GIT binary patch") || strings.Contains(review, "a/ignored") {
		t.Fatal("unexpected review bytes")
	}
	sh("parent", "printf 'newer\\n' > chosen")
	stale := run(false, "", "worker", "apply", "--id", "child", "--digest", sum)
	if !strings.Contains(stale, "stale worker base") {
		t.Fatal("changed selected WIP not rejected as stale")
	}
	sh("parent", `test ! -e binary-file; printf 'selected\n' > chosen`)
	oldHead := sh("parent", "git rev-parse HEAD")
	if !oid(oldHead) {
		t.Fatal("invalid parent commit")
	}
	sh("parent", "git commit -q --allow-empty -m 'new commit with unchanged tree'")
	stale = run(false, "", "worker", "apply", "--id", "child", "--digest", sum)
	if !strings.Contains(stale, "stale worker base") {
		t.Fatal("new commit with identical tree accepted")
	}
	sh("parent", "git checkout -q --detach "+oldHead)
	bay("worker", "apply", "--id", "child", "--digest", sum)
	sh("parent", `test "$(cat tracked)" = worker; test "$(wc -c <binary-file)" -eq 3; test "$(cat ignored)" = ignored; test "$(cat notshared)" = unselected; git diff --cached --quiet`)
	run(false, "", "worker", "apply", "--id", "child", "--digest", sum)
	bay("worker", "create", "--parent", "parent", "--id", "short", "--ttl", "1ns")
	run(false, "", "exec", "short", "--", "true")
	bay("worker", "gc")
	p, e = s.Load("short")
	if e != nil {
		t.Fatal(e)
	}
	state, e = d.State(p.VM)
	if e != nil || state != "missing" || p.Phase != "retired" {
		t.Fatal("expired VM still retained")
	}
	bay("worker", "discard", "--id", "child")
	run(false, "", "worker", "review", "--id", "child", "--digest", sum)
	bay("stop", "parent")
	bay("set-network", "parent", "balanced")
	bay("start", "parent")
	receipt := run(true, "fixture-only\n", push...)
	if !strings.Contains(receipt, "publication confirmed") || isolatedGit(dest, "", "cat-file", "-e", ref+":chosen") != nil {
		t.Fatal("push not confirmed by destination")
	}
	count := hits.Load()
	run(false, "fixture-only\n", push...)
	if count != hits.Load() {
		t.Fatal("pushed an already attempted ref again")
	}
	push[6] = "refs/heads/bay-wip/parent/denied"
	failure := run(false, "other-fixture\n", push...)
	if !strings.Contains(failure, "NOT confirmed") || !strings.Contains(failure, "local checkpoint") {
		t.Fatal("ambiguous publication not identified")
	}
	count = hits.Load()
	run(false, "fixture-only\n", push...)
	if count != hits.Load() {
		t.Fatal("replayed failed publication")
	}
	bay("stop", "parent")
}
