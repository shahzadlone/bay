package app

import (
	"bytes"
	"encoding/json"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"bay.local/bay/internal/core"
	"bay.local/bay/internal/msb"
)

func TestCapacityRegistryCLI(t *testing.T) {
	root := filepath.Join(t.TempDir(), "state")
	t.Setenv("BAY_HOME", root)
	t.Setenv("BAY_MSB", filepath.Join(root, "must-not-run"))
	run := func(id string) (string, error) {
		var out bytes.Buffer
		err := Run([]string{"capacity", id}, nil, &out, io.Discard)
		return out.String(), err
	}
	if _, err := run("unknown"); err == nil {
		t.Fatal("accepted absent registry")
	}
	if _, err := os.Stat(root); !os.IsNotExist(err) {
		t.Fatal("query created registry", err)
	}
	s, e := core.Open(root)
	if e != nil {
		t.Fatal(e)
	}
	p := &core.Project{ID: "sample", Version: core.Schema, VM: "bay-sample", Image: strings.Repeat("a", 64), Owner: s.Owner(), Generation: 1, Network: "off", Memory: 384, CPUs: 1, Phase: "retired"}
	if e := s.Save(p); e != nil {
		t.Fatal(e)
	}
	if _, err := run("unknown"); !os.IsNotExist(err) {
		t.Fatal("unknown project:", err)
	}
	path := filepath.Join(root, "projects", "sample.json")
	before, e := os.Stat(path)
	if e != nil {
		t.Fatal(e)
	}
	data, e := os.ReadFile(path)
	if e != nil {
		t.Fatal(e)
	}
	for _, broken := range []bool{false, true} {
		if broken {
			if err := os.Symlink(filepath.Join(root, "absent"), filepath.Join(root, "runtime")); err != nil {
				t.Fatal(err)
			}
		}
		out, err := run("sample")
		var report struct {
			msb.Admission
			Project string
			Scope   string
		}
		if e := json.Unmarshal([]byte(out), &report); e != nil {
			t.Fatal(e, err)
		}
		if (err == nil) != report.Admitted || report.Project != "sample" || !strings.Contains(report.Scope, "not a reservation") || report.MemoryMiB != 384 || report.DiskGiB != 2 || report.CPUs != 1 || (!report.Admitted && (report.Reason == "" || err.Error() != report.Reason)) {
			t.Fatalf("unexpected capacity response: %s (%v)", out, err)
		}
		if broken && (report.Admitted || report.DiskBytes != nil) {
			t.Fatal("indeterminate disk admitted:", out)
		}
		t.Logf("broken runtime path=%v: %s", broken, out)
	}
	after, e := os.Stat(path)
	if e != nil {
		t.Fatal(e)
	}
	afterData, e := os.ReadFile(path)
	if e != nil || !os.SameFile(before, after) || !before.ModTime().Equal(after.ModTime()) || !bytes.Equal(data, afterData) {
		t.Fatal("capacity mutated project", e)
	}
	locks, e := os.ReadDir(filepath.Join(root, "locks"))
	if e != nil || len(locks) != 0 {
		t.Fatal("query acquired persistent lock", e)
	}
}
