package app

import (
	"bytes"
	"context"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"bay.local/bay/internal/core"
	"bay.local/bay/internal/gitstate"
)

func TestRepositoryIndicators(t *testing.T) {
	for _, tc := range []struct {
		tracking             string
		dirty, ahead, behind int
		want                 string
	}{
		{"tracked", 0, 0, 0, "clean, in sync (local ref)"},
		{"tracked", 2, 0, 0, "2 dirty · 0 ahead, 0 behind"},
		{"tracked", 0, 1, 0, "clean · 1 ahead, 0 behind"},
		{"tracked", 3, 2, 5, "3 dirty · 2 ahead, 5 behind"},
		{"tracked", 0, 0, 4, "clean · 0 ahead, 4 behind"},
		{"no-upstream", 0, 0, 0, "clean · no upstream"},
		{"detached", 1, 0, 0, "1 dirty · detached HEAD"},
		{"unknown", 0, 0, 0, "clean · upstream unknown"},
	} {
		g := gitReport{Snapshot: gitstate.Snapshot{Kind: "github", Tracking: tc.tracking, Dirty: tc.dirty, Ahead: tc.ahead, Behind: tc.behind}, Source: "guest"}
		if got := g.String(); got != "GitHub · "+tc.want {
			t.Errorf("%+v: got %q, want %q", g.Snapshot, got, tc.want)
		}
	}
}

func TestBusyGitProbeSkipsWorkspace(t *testing.T) {
	s, err := core.Open(filepath.Join(t.TempDir(), "registry"))
	if err != nil {
		t.Fatal(err)
	}
	a := App{S: s}
	p := core.Project{ID: "demo", VM: "bay-demo", Owner: s.Owner(), Version: core.Schema, Image: strings.Repeat("1", 64), Generation: 1, Network: "off", Memory: 384, CPUs: 1, Phase: "running"}
	if err := s.Save(&p); err != nil {
		t.Fatal(err)
	}
	unlock, err := s.Lock(p.ID)
	if err != nil {
		t.Fatal(err)
	}
	defer unlock()
	if g := a.liveGit(context.Background(), &p, "running"); g.Source != "unknown" {
		t.Fatalf("busy guest returned a fresh indicator: %+v", g)
	}
}

func TestListGitWithoutBootingOrConfusingReplacedDisk(t *testing.T) {
	root := filepath.Join(t.TempDir(), "registry")
	t.Setenv("BAY_HOME", root)
	t.Setenv("BAY_MSB", filepath.Join(root, "no-runtime"))
	s, err := core.Open(root)
	if err != nil {
		t.Fatal(err)
	}
	p := core.Project{ID: "alpha", VM: "bay-alpha", Owner: s.Owner(), Version: core.Schema, Image: strings.Repeat("1", 64), Generation: 1, Network: "off", Memory: 384, CPUs: 1, Phase: "stopped", Repo: "https://github.com/example/demo.git"}
	if err := s.Save(&p); err != nil {
		t.Fatal(err)
	}
	run := func(args ...string) string {
		t.Helper()
		var out bytes.Buffer
		if err := Run(append([]string{"list"}, args...), nil, &out, io.Discard); err != nil {
			t.Fatal(err)
		}
		return out.String()
	}
	if got := run(); !strings.Contains(got, "GitHub seed · status unknown") {
		t.Fatal(got)
	}
	report := gitReport{Snapshot: gitstate.Snapshot{Kind: "github", Tracking: "tracked", Dirty: 1, Ahead: 2}, Source: "cached", ObservedAt: "2026-01-02T03:04:05Z"}
	b, err := json.Marshal(gitReceipt{VM: p.VM, Generation: p.Generation, Report: report})
	if err != nil {
		t.Fatal(err)
	}
	a := App{S: s}
	if err := os.WriteFile(a.gitPath(&p), b, 0600); err != nil {
		t.Fatal(err)
	}
	if got := run(); !strings.Contains(got, "last: GitHub · 1 dirty · 2 ahead") {
		t.Fatal(got)
	}
	if got := run("--json"); strings.Contains(got, `"git":`) {
		t.Fatal("unexpected guest observation in registry-only output", got)
	}
	var rows []workspaceRow
	if err := json.Unmarshal([]byte(run("--json", "--git")), &rows); err != nil || len(rows) != 1 || rows[0].ID != p.ID || rows[0].Git != report {
		t.Fatal(rows, err)
	}
	p.VM = "bay-next"
	if err := s.Save(&p); err != nil {
		t.Fatal(err)
	}
	if got := run(); !strings.Contains(got, "status unknown") {
		t.Fatal("reused prior disk's receipt", got)
	}
	if _, err := os.Stat(filepath.Join(root, "runtime")); !os.IsNotExist(err) {
		t.Fatal("list touched runtime for stopped project", err)
	}
}
