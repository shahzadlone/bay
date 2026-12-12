package app

import (
	"bytes"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"bay.local/bay/internal/core"
	"bay.local/bay/internal/profile"
)

func TestProfileSetExplicitProjects(t *testing.T) {
	check := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	s, err := core.Open(filepath.Join(t.TempDir(), "registry"))
	check(err)
	a := App{S: s, Out: io.Discard, Err: io.Discard}
	manifest := filepath.Join(t.TempDir(), "profile.json")
	check(os.WriteFile(manifest, []byte(`{"version":1,"files":[]}`), 0600))
	var review bytes.Buffer
	check(profile.Run(s.Root, []string{"diff", "--channel", "approved", manifest}, &review))
	fields := strings.Fields(review.String())
	digest := fields[len(fields)-1]
	check(profile.Run(s.Root, []string{"publish", "--channel", "approved", "--approve-scope", digest}, io.Discard))

	seed := func(id, phase, parent string) *core.Project {
		p := &core.Project{ID: id, VM: "bay-" + id, Version: core.Schema, Image: strings.Repeat("1", 64), Network: "off", Memory: 128, CPUs: 1, Owner: s.Owner(), Phase: phase, Generation: 1, Parent: parent}
		check(s.Save(p))
		return p
	}
	assertRef := func(id, ref string) {
		t.Helper()
		p, err := s.Load(id)
		check(err)
		if p.Profile != ref || p.Applied != "" {
			t.Fatalf("%s: selection %q, applied %q; want %q queued only", id, p.Profile, p.Applied, ref)
		}
	}
	seed("alpha", "running", "")
	seed("beta", "stopped", "")
	seed("other", "stopped", "")
	seed("worker", "running", "alpha")
	pending := seed("pending", "stopped", "")
	check(os.WriteFile(a.swapPath(pending), []byte("pending"), 0600))
	invalid := [][]string{
		{"alpha", "@approved", "--", "absent"},
		{"alpha", "@approved", "--", "beta", "beta"},
		{"alpha", "@approved", "--", "worker"},
		{"alpha", "@approved", "--", "pending"},
		{"alpha", "@approved", "--", "xyz/*"},
		{"alpha", "@unknown", "--", "beta"},
		{"alpha", strings.Repeat("2", 64), "--", "beta"},
		{"alpha", "@approved", "beta"},
		{"alpha", "@approved", "--"},
	}
	for _, phase := range []string{"retired", "retiring", "importing", "starting", "stopping", "maintenance", "failed", "creating"} {
		seed(phase, phase, "")
		invalid = append(invalid, []string{"alpha", "@approved", "--", phase})
	}
	for _, args := range invalid {
		if err := a.setProfile(args); err == nil {
			t.Fatalf("accepted %q", args)
		}
		assertRef("alpha", "")
		assertRef("beta", "")
	}
	check(a.setProfile([]string{"beta", "@approved", "--", "alpha"}))
	assertRef("alpha", "@approved")
	assertRef("beta", "@approved")
	assertRef("other", "")
	check(a.setProfile([]string{"alpha", digest, "--", "beta"}))
	assertRef("alpha", digest)
	assertRef("beta", digest)
	check(a.setProfile([]string{"alpha", "@approved"}))
	assertRef("alpha", "@approved")
	assertRef("beta", digest)
}
