package policy

import (
	"errors"
	"os"
	"path/filepath"
	"testing"
)

func TestRetireGrantsDoesNotRemoveNeighbors(t *testing.T) {
	root := t.TempDir()
	for _, vm := range []string{"bay-one", "bay-two"} {
		p := grantsDir(root, vm)
		if e := os.MkdirAll(p, 0700); e != nil {
			t.Fatal(e)
		}
		if e := os.WriteFile(filepath.Join(p, "model.json"), []byte("synthetic credential"), 0600); e != nil {
			t.Fatal(e)
		}
	}
	extra := filepath.Join(grantsDir(root, "bay-one"), "unexpected")
	if e := os.Mkdir(extra, 0700); e != nil {
		t.Fatal(e)
	}
	if Forget(root, "bay-one") == nil {
		t.Fatal("unexpected content was recursively removed")
	}
	if _, e := os.Stat(extra); e != nil {
		t.Fatal(e)
	}
	if e := os.Remove(extra); e != nil {
		t.Fatal(e)
	}
	if e := Forget(root, "bay-one"); e != nil {
		t.Fatal(e)
	}
	if _, e := os.Stat(grantsDir(root, "bay-one")); !errors.Is(e, os.ErrNotExist) {
		t.Fatal(e)
	}
	if _, e := os.Stat(filepath.Join(grantsDir(root, "bay-two"), "model.json")); e != nil {
		t.Fatal(e)
	}
}
