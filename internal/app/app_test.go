package app

import (
	"bay.local/bay/internal/core"
	"errors"
	"flag"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestSeedHeadIsVerifiedBeforeEnrollment(t *testing.T) {
	p, id, remote, e := seed(t.TempDir(), "", "")
	if e != nil || id == "" || remote != "" {
		t.Fatal(id, remote, e)
	}
	q, id2, _, e := seed(t.TempDir(), p, id)
	if e != nil || q != p || id2 != id {
		t.Fatal(q, id2, e)
	}
	if _, _, _, e = seed(t.TempDir(), p, strings.Repeat("1", 40)); e == nil {
		t.Fatal("unverified revision accepted")
	}
	for _, v := range []string{"file:///home/private", "ssh://user@host/repo", "https://token@host/repo", "https://host/repo?token=key"} {
		if cleanURL(v) == nil {
			t.Fatalf("unsafe source accepted: %q", v)
		}
	}
}
func TestExplicitOptionsOverrideRecipeAndNoHostHook(t *testing.T) {
	f := filepath.Join(t.TempDir(), "recipe.json")
	if e := os.WriteFile(f, []byte(`{"version":1,"network":"open","entry":"exec","args":["echo","from recipe"]}`), 0600); e != nil {
		t.Fatal(e)
	}
	fs := flag.NewFlagSet("test", flag.ContinueOnError)
	fs.String("network", "", "network")
	fs.String("entry", "", "entry")
	if e := fs.Parse([]string{"--network", "off", "--entry", "shell"}); e != nil {
		t.Fatal(e)
	}
	p := core.Project{Network: "off"}
	src, preset, commit := "", "shell", ""
	var args []string
	if e := applyRecipe(fs, f, &p, &src, &preset, &args, &commit); e != nil || p.Network != "off" || preset != "shell" || args != nil {
		t.Fatal(p, preset, args, e)
	}
	if e := os.WriteFile(f, []byte(`{"version":1,"host_hook":"whoami"}`), 0600); e != nil {
		t.Fatal(e)
	}
	if applyRecipe(fs, f, &p, &src, &preset, &args, &commit) == nil {
		t.Fatal("unknown executable field accepted")
	}
}
func TestKeyNeverOverwritesAndIsOutsideRegistry(t *testing.T) {
	dir := t.TempDir()
	if e := os.Chmod(dir, 0700); e != nil {
		t.Fatal(e)
	}
	root := filepath.Join(dir, "registry")
	if e := os.Mkdir(root, 0700); e != nil {
		t.Fatal(e)
	}
	if newKey(root, filepath.Join(root, "bad")) == nil {
		t.Fatal("key inside registry")
	}
	key := filepath.Join(dir, "recovery.key")
	if e := newKey(root, key); e != nil {
		t.Fatal(e)
	}
	b, e := os.ReadFile(key)
	if e != nil || len(b) != 32 {
		t.Fatal(e)
	}
	if e = newKey(root, key); !errors.Is(e, os.ErrExist) {
		t.Fatal(e)
	}
	after, _ := os.ReadFile(key)
	if string(after) != string(b) {
		t.Fatal("old key overwritten")
	}
}
