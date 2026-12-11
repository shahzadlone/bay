package app

import (
	"bay.local/bay/internal/core"
	"testing"
)

func TestCrossHarnessCapture(t *testing.T) {
	const a = "11111111-1111-1111-1111-111111111111"
	const b = "22222222-2222-2222-2222-222222222222"
	p := core.Project{EntryKind: "omp", Cwd: "/work/repo/one", Conversation: a}
	if e := chooseEntry(&p, "pi", []string{"pi"}, "/work/repo/two", ""); e != nil {
		t.Fatal(e)
	}
	if p.Conversation != "" {
		t.Fatal("wrong conversation inherited")
	}
	capture(&p, info{Mode: "omp", Conversation: a, Cwd: "/work/repo/one"})
	if p.Conversation != "" {
		t.Fatal("stale guest state adopted")
	}
	capture(&p, info{Mode: "pi", Conversation: b, Live: true, Cwd: "/work/repo/two"})
	if e := chooseEntry(&p, "shell", []string{"/bin/sh"}, "", ""); e != nil {
		t.Fatal(e)
	}
	if p.Conversation != "" {
		t.Fatal("shell given a native ID")
	}
	if e := chooseEntry(&p, "omp", []string{"omp"}, "", ""); e != nil || p.Conversation != a || p.Cwd != "/work/repo/one" {
		t.Fatal(p, e)
	}
	if e := chooseEntry(&p, "pi", []string{"pi"}, "", ""); e != nil || p.Conversation != b || p.Cwd != "/work/repo/two" {
		t.Fatal(p, e)
	}
	if e := chooseEntry(&p, "pi", []string{"pi"}, "", "../bad"); e == nil {
		t.Fatal("path used as native ID")
	}
}
