package sessionmap

import (
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
)

func sandbox(t *testing.T) store {
	t.Helper()
	dir := t.TempDir()
	t.Setenv("XDG_STATE_HOME", filepath.Join(dir, "state"))
	s, err := locations(filepath.Join(dir, "maps", "map.json"))
	if err != nil {
		t.Fatal(err)
	}
	run(t, s, "init")
	return s
}
func run(t *testing.T, s store, args ...string) string {
	t.Helper()
	var buf bytes.Buffer
	if err := s.command(args[0], args[1:], &buf); err != nil {
		t.Fatalf("%q: %v", args, err)
	}
	return strings.TrimSpace(buf.String())
}
func deny(t *testing.T, s store, args ...string) {
	t.Helper()
	var buf bytes.Buffer
	if err := s.command(args[0], args[1:], &buf); err == nil {
		t.Fatalf("accepted %q", args)
	}
}
func TestBindingIdentityAndRevocation(t *testing.T) {
	s := sandbox(t)
	g := run(t, s, "add", "group", "one")
	id := run(t, s, "add", "local", "computer")
	dir := t.TempDir()
	run(t, s, "bind", id, dir, "--", "/bin/echo", "a; touch injected")
	run(t, s, "rename", id, "new name")
	run(t, s, "reparent", id, g)
	var listed []struct{ ID, Name, Status string }
	if err := json.Unmarshal([]byte(run(t, s, "list", "--json")), &listed); err != nil {
		t.Fatal(err)
	}
	if len(listed) != 2 || listed[1].ID != id || listed[1].Name != "new name" || listed[1].Status != "LOCAL UNCONFINED" {
		t.Fatal(listed)
	}
	data, err := os.ReadFile(s.path)
	if err != nil {
		t.Fatal(err)
	}
	if bytes.Contains(data, []byte(dir)) || bytes.Contains(data, []byte("echo")) {
		t.Fatal("portable map exposed binding")
	}
	copyMap := store{filepath.Join(filepath.Dir(s.path), "copy.json"), s.private}
	if err = os.WriteFile(copyMap.path, data, 0600); err != nil {
		t.Fatal(err)
	}
	if run(t, copyMap, "bindings") != "{}" {
		t.Fatal("copied map inherited authority")
	}
	entries, err := s.load()
	if err != nil {
		t.Fatal(err)
	}
	e := entries.Entries[entries.index(id)]
	old, err := s.bindings()
	if err != nil {
		t.Fatal(err)
	}
	// If the revocation check regresses, the test must fail, not exec over itself.
	old[id] = binding{Dir: dir, Argv: []string{filepath.Join(dir, "missing-program")}}
	run(t, s, "unbind", id)
	if err = s.openSelection(e, old); err == nil || !strings.Contains(err.Error(), "authorization changed") {
		t.Fatalf("stale launch: %v", err)
	}
	deny(t, s, "open", id)
	run(t, s, "bind", id, dir, "--", "/bin/echo")
	run(t, s, "remove", id)
	if run(t, s, "bindings") != "{}" {
		t.Fatal("removed entry retained authority")
	}
}
func TestInvalidEditsLeaveMapUnchanged(t *testing.T) {
	s := sandbox(t)
	a := run(t, s, "add", "group", "A")
	b := run(t, s, "add", "--parent", a, "group", "B")
	c := run(t, s, "add", "bay", "API", "api")
	before, err := os.ReadFile(s.path)
	if err != nil {
		t.Fatal(err)
	}
	deny(t, s, "reparent", a, b)
	deny(t, s, "remove", a)
	deny(t, s, "reparent", a, c)
	deny(t, s, "add", "bay", "duplicate", "api")
	deny(t, s, "rename", c, "bad\x1b[2J")
	deny(t, s, "add", "bay", "Bad", "--help")
	deny(t, s, "bind", c, t.TempDir(), "--", "/bin/echo")
	after, err := os.ReadFile(s.path)
	if err != nil || !bytes.Equal(before, after) {
		t.Fatal("rejected edit changed map", err)
	}
	// A valid ID and map path do not grant permission to override a local command.
	if err = os.WriteFile(s.path, bytes.Replace(before, []byte(`"name": "A"`), []byte(`"argv":["/bin/sh"], "name": "A"`), 1), 0600); err != nil {
		t.Fatal(err)
	}
	deny(t, s, "list")
}
func TestFolderImportIsPreviewFirst(t *testing.T) {
	s := sandbox(t)
	dir := t.TempDir()
	for _, name := range []string{"zeta", "alpha", ".secret"} {
		if err := os.Mkdir(filepath.Join(dir, name), 0700); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.Symlink(filepath.Join(dir, "zeta"), filepath.Join(dir, "link")); err != nil {
		t.Fatal(err)
	}
	if got := run(t, s, "import-folders", dir); got != `["alpha","zeta"]` {
		t.Fatal(got)
	}
	if got := run(t, s, "list", "--json"); got != "[]" {
		t.Fatal(got)
	}
	ids := strings.Fields(run(t, s, "import-folders", "--apply", dir))
	if len(ids) != 2 {
		t.Fatal(ids)
	}
	if got := run(t, s, "import-folders", dir); got != "[]" {
		t.Fatal(got)
	}
	for _, id := range ids {
		deny(t, s, "open", id)
	}
	if got := run(t, s, "bindings"); got != "{}" {
		t.Fatal(got)
	}
}
func TestKeysDiscardPasteAndControlStrings(t *testing.T) {
	var d keys
	var got []string
	for _, b := range []byte("\x1b[200~q\r\x1b[A\x1b[201~\x1b]0;q\r\x07\x1bOA\x1b[Bé") {
		if k := d.feed(b); k != "" {
			got = append(got, k)
		}
	}
	if !slices.Equal(got, []string{"up", "down", "é"}) {
		t.Fatal(got)
	}
}

func TestRetargetPreservesIDWithoutResurrectingLocalApproval(t *testing.T) {
	s := sandbox(t)
	id := run(t, s, "add", "local", "Service")
	run(t, s, "bind", id, t.TempDir(), "--", "/bin/echo")
	deny(t, s, "retarget", id, "bay", "--invalid")
	if run(t, s, "bindings") == "{}" {
		t.Fatal("rejected edit revoked binding")
	}
	run(t, s, "retarget", id, "bay", "service")
	tr, err := s.load()
	if err != nil || tr.Entries[0].ID != id || tr.Entries[0].Bay != "service" {
		t.Fatal(tr, err)
	}
	run(t, s, "retarget", id, "local")
	if run(t, s, "bindings") != "{}" {
		t.Fatal("stale local launch survived migration")
	}
	deny(t, s, "open", id)
}
