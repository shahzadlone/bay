package sessionmap

import (
	"bytes"
	"crypto/sha256"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

const recipeRepo = "https://example.org/demo.git"
const recipeBytes = `{"version":1,"image":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","entry":"shell"}`

func pin(b string) string { return fmt.Sprintf("%x", sha256.Sum256([]byte(b))) }
func recorder(t *testing.T) string {
	t.Helper()
	exe, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(t.TempDir(), "bay-contract-recorder")
	if err = os.Symlink(exe, path); err != nil {
		t.Fatal(err)
	}
	return path
}
func recipeFixture(t *testing.T) (store, string, string, string) {
	t.Helper()
	s := sandbox(t)
	bay := recorder(t)
	t.Setenv("SESSION_MAP_PANE_TEST", "run")
	t.Setenv("SESSION_MAP_BAY", bay)
	id := run(t, s, "add", "bay", "Portable", "fresh")
	file := filepath.Join(filepath.Dir(bay), "reviewed.json")
	if err := os.WriteFile(file, []byte(recipeBytes), 0600); err != nil {
		t.Fatal(err)
	}
	run(t, s, "recipe", "--repo", recipeRepo, "--digest", pin(recipeBytes), id)
	run(t, s, "bind-recipe", id, file)
	return s, id, file, bay
}
func rejection(t *testing.T, s store, want string, args ...string) {
	t.Helper()
	var out bytes.Buffer
	err := s.command(args[0], args[1:], &out)
	if err == nil || !strings.Contains(err.Error(), want) {
		t.Fatalf("%v: want rejection %q, got %v output=%q", args, want, err, out.String())
	}
}
func TestRecipeRequiresIndependentApprovalOfExactTarget(t *testing.T) {
	s, id, file, _ := recipeFixture(t)
	changed := recipeBytes + "\n"
	if err := os.WriteFile(file, []byte(changed), 0600); err != nil {
		t.Fatal(err)
	}
	rejection(t, s, "bytes do not match", "enroll", "--fresh", id)
	tr, err := s.load()
	if err != nil {
		t.Fatal(err)
	}
	e := &tr.Entries[0]
	e.Digest = pin(changed)
	if err = save(s.path, tr); err != nil {
		t.Fatal(err)
	}
	rejection(t, s, "no matching approval", "enroll", "--fresh", id)
	e.Digest = pin(recipeBytes)
	e.Repo = "https://example.org/other.git"
	if err = save(s.path, tr); err != nil {
		t.Fatal(err)
	}
	rejection(t, s, "no matching approval", "enroll", "--fresh", id)
	e.Repo = recipeRepo
	e.Bay = "different"
	if err = save(s.path, tr); err != nil {
		t.Fatal(err)
	}
	rejection(t, s, "no matching approval", "enroll", "--fresh", id)
	e.Kind = "local"
	e.Repo, e.Bay, e.Digest = "", "", ""
	if err = save(s.path, tr); err != nil {
		t.Fatal(err)
	}
	rejection(t, s, "no machine-local binding", "open", id)
}
func TestFreshMachineEnrollsOnlyReviewedSnapshot(t *testing.T) {
	src, id, file, _ := recipeFixture(t)
	content, err := os.ReadFile(src.path)
	if err != nil {
		t.Fatal(err)
	}
	if bytes.Contains(content, []byte(file)) {
		t.Fatal("portable map exposed machine path")
	}
	t.Setenv("XDG_STATE_HOME", filepath.Join(t.TempDir(), "state"))
	dst, err := locations(filepath.Join(t.TempDir(), "map.json"))
	if err != nil {
		t.Fatal(err)
	}
	if err = os.WriteFile(dst.path, content, 0600); err != nil {
		t.Fatal(err)
	}
	rejection(t, dst, "no matching approval", "enroll", "--fresh", id)
	run(t, dst, "bind-recipe", id, file)
	deny(t, dst, "enroll", id)
	result := run(t, dst, "enroll", "--fresh", id)
	if !strings.Contains(result, "fresh:"+pin(recipeBytes)) {
		t.Fatalf("Bay did not receive reviewed bytes: %s", result)
	}
	after, err := os.ReadFile(file)
	if err != nil || bytes.Equal(after, []byte(recipeBytes)) {
		t.Fatal("recorder did not substitute original pathname before reading inherited snapshot", err)
	}
	rejection(t, dst, "bytes do not match", "enroll", "--fresh", id)
}
func TestFreshEnrollRefusesUnknownRegistryAndMissingDisk(t *testing.T) {
	s, id, file, bay := recipeFixture(t)
	t.Setenv("SESSION_MAP_BAY", "/bin/echo")
	rejection(t, s, "cannot verify absence", "enroll", "--fresh", id)
	t.Setenv("SESSION_MAP_BAY", bay)
	gap := run(t, s, "add", "bay", "Lost", "gap")
	run(t, s, "recipe", "--repo", recipeRepo, "--digest", pin(recipeBytes), gap)
	run(t, s, "bind-recipe", gap, file)
	if list := run(t, s, "list"); !strings.Contains(list, "missing disk (registered)") || !strings.Contains(list, "recipe-only (fresh)") {
		t.Fatal(list)
	}
	rejection(t, s, "already registered", "enroll", "--fresh", gap)
	run(t, s, "recipe", "--clear", gap)
	if b := run(t, s, "bindings"); strings.Contains(b, gap) {
		t.Fatal("clear left recipe approval")
	}
}
func TestRecipeMetadataRejectsCredentialsAndLocalReferences(t *testing.T) {
	s := sandbox(t)
	id := run(t, s, "add", "bay", "Work", "work")
	for _, repo := range []string{"file:///home/test", "/tmp/work", "https://user:pass@example.org/x", "https://example.org/x?token=y", "https://example.org/x#no", "https://127.0.0.1/x", "https://localhost/x", "https://test.local/x", "https://example.org/%1b", "https://example.org/x\\redirect"} {
		deny(t, s, "recipe", "--repo", repo, "--digest", pin(recipeBytes), id)
	}
	deny(t, s, "recipe", "--repo", recipeRepo, "--digest", "/tmp/recipe.json", id)
	run(t, s, "recipe", "--repo", recipeRepo, "--digest", pin(recipeBytes), id)
	deny(t, s, "bind-recipe", id, "./arbitrary-repo-script")
}
func TestRecipePaneRequiresFreshConfirmation(t *testing.T) {
	s, _, _, bay := recipeFixture(t)
	p := startPane(t, s, bay)
	p.until(t, "recipe-only (fresh)")
	p.send(t, "n")
	p.until(t, "FRESH ENROLLMENT - not a restore")
	p.send(t, "\r\x1b")
	p.until(t, "recipe-only (fresh)")
	p.send(t, "n")
	p.until(t, "y: create NEW project")
	p.send(t, "y")
	p.until(t, "\x1b[?1049l")
	p.until(t, "fresh:"+pin(recipeBytes))
	p.finish(t)
}
func TestRecipePaneEnterNeverEnrolls(t *testing.T) {
	s, _, _, bay := recipeFixture(t)
	p := startPane(t, s, bay)
	p.until(t, "recipe-only (fresh)")
	p.send(t, "\r")
	p.until(t, "received: open --id fresh")
	p.finish(t)
}
