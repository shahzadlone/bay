package core

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestNestedBindingsAndForeignRecords(t *testing.T) {
	root := filepath.Join(t.TempDir(), "state")
	s, e := Open(root)
	if e != nil {
		t.Fatal(e)
	}
	base := t.TempDir()
	sub := filepath.Join(base, "sub", "deeper")
	if e = os.MkdirAll(sub, 0700); e != nil {
		t.Fatal(e)
	}
	p := Project{ID: "outer", VM: "bay-outer", Image: strings.Repeat("a", 64), Binding: base, Network: "off", Memory: 256, CPUs: 1, Version: 1, Phase: "stopped", Owner: s.Owner(), Generation: 1}
	if e = s.Save(&p); e != nil {
		t.Fatal(e)
	}
	p.ID = "inner"
	p.VM = "bay-inner"
	p.Binding = filepath.Dir(sub)
	if e = s.Save(&p); e != nil {
		t.Fatal(e)
	}
	if id, e := s.Resolve(sub); id != "inner" || e != nil {
		t.Fatalf("resolved %s: %v", id, e)
	}
	p.Phase = "retired"
	if e = s.Save(&p); e != nil {
		t.Fatal(e)
	}
	if id, e := s.Resolve(sub); id != "outer" || e != nil {
		t.Fatal(id, e)
	}
	p.Owner = "other-registry"
	if s.Save(&p) == nil {
		t.Fatal("foreign registry was allowed to save")
	}
	if _, e = s.Lock("../outside"); e == nil {
		t.Fatal("traversal accepted")
	}
	same, e := Open(root)
	if e != nil || same.Owner() != s.Owner() {
		t.Fatal("lost owner identity", e)
	}
}
func TestRegistrationRefusesUnmarkedAndSharedState(t *testing.T) {
	for _, test := range []string{"nonempty", "public", "link"} {
		t.Run(test, func(t *testing.T) {
			dir := filepath.Join(t.TempDir(), "state")
			if e := os.Mkdir(dir, 0700); e != nil {
				t.Fatal(e)
			}
			switch test {
			case "nonempty":
				if e := os.WriteFile(filepath.Join(dir, "mine"), []byte("keep"), 0600); e != nil {
					t.Fatal(e)
				}
			case "public":
				if e := os.Chmod(dir, 0755); e != nil {
					t.Fatal(e)
				}
			case "link":
				alias := dir + "-link"
				if e := os.Symlink(dir, alias); e != nil {
					t.Fatal(e)
				}
				dir = alias
			}
			if _, e := Open(dir); e == nil {
				t.Fatal("wrong state root admitted")
			}
			if _, e := os.Stat(filepath.Join(dir, "owner")); !errors.Is(e, os.ErrNotExist) {
				t.Fatal("unexpected claim marker", e)
			}
		})
	}
}
