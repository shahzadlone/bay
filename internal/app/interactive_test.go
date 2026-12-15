package app

import (
	"bytes"
	"os"
	"strings"
	"testing"
	"unicode/utf8"

	"bay.local/bay/internal/core"
	"bay.local/bay/internal/gitstate"
)

func TestDashboardScrollsThroughWrappedMetrics(t *testing.T) {
	row := workspaceRow{
		Project: core.Project{ID: strings.Repeat("a", 64), Phase: "stopped"},
		Git: gitReport{Source: "cached", Snapshot: gitstate.Snapshot{
			Kind: "github", Dirty: 12, Tracking: "tracked", Ahead: 2, Behind: 11,
		}},
	}
	d := dashboard{rows: []workspaceRow{row, {Project: core.Project{ID: "z", Phase: "running"}}}}
	// A single body line forces every piece of the selected project to
	// scroll by, including both sides of the cached upstream comparison.
	d.layout(16, 3)
	var shown strings.Builder
	for i := 0; i < 32 && d.selected == 0; i++ {
		frame := d.frame()
		_, body, ok := strings.Cut(frame, "\r\n> ")
		line, _, _ := strings.Cut(body, "\x1b")
		if !ok || !utf8.ValidString(line) || utf8.RuneCountInString(line) > 14 {
			t.Fatalf("bad narrow display: %q", frame)
		}
		shown.WriteString(strings.ReplaceAll(line, " ", ""))
		d.move(1)
	}
	want := row.ID + row.Phase + strings.ReplaceAll(row.Git.String(), " ", "")
	if d.selected != 1 || shown.String() != want {
		t.Fatalf("down skipped project details: %q, want %q", shown.String(), want)
	}
	d.move(-1)
	if frame := d.frame(); !strings.Contains(frame, "behind") {
		t.Fatalf("up skipped last metric: %q", frame)
	}
	d.layout(160, 8)
	if frame := d.frame(); !strings.Contains(frame, row.Git.String()) || !strings.Contains(frame, "z ") {
		t.Fatalf("resize did not reflow the workspace: %q", frame)
	}
}

func TestDashboardRequiresVisibleOpenWarning(t *testing.T) {
	d := dashboard{rows: []workspaceRow{{Project: core.Project{ID: strings.Repeat("x", 64)}}}}
	d.layout(16, 3)
	d.confirm = true
	if frame := d.frame(); d.confirm || !strings.Contains(frame, "Resize") {
		t.Fatalf("allowed confirmation without room for warning: %q", frame)
	}
	d.layout(80, 6)
	d.confirm = true
	if frame := d.frame(); !strings.Contains(frame, d.rows[0].ID) || !strings.Contains(frame, "shared input") {
		t.Fatalf("missing project or shared input warning: %q", frame)
	}
}

func TestDashboardRejectsRedirectedIO(t *testing.T) {
	r, w, err := os.Pipe()
	if err != nil {
		t.Fatal(err)
	}
	defer r.Close()
	defer w.Close()
	var out bytes.Buffer
	a := App{In: r, Out: &out}
	if err := a.interactive(nil); err == nil || out.Len() != 0 {
		t.Fatalf("dashboard wrote to a pipe: %q (%v)", out.String(), err)
	}
}
