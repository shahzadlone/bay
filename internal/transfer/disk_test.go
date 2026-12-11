package transfer

import (
	"bytes"
	"errors"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestDiskImportCapacityBoundary(t *testing.T) {
	key := make([]byte, 32)
	for _, tc := range []struct {
		name     string
		global   int
		disk     int
		wantErr  string
	}{
		{"legacy default", 2048, 0, ""},
		{"explicit default", 2048, 2, ""},
		{"unknown per-project capacity", 2048, 3, "invalid or duplicate portable project"},
		{"negative per-project capacity", 2048, -8, "invalid or duplicate portable project"},
		{"unknown library default", 4096, 4, "unsupported archive resources"},
		{"missing library default", 0, 0, "unsupported archive resources"},
		{"native disk smaller than claimed", 2048, 8, "checking native snapshot resources"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			s, d := registry(t)
			arc := filepath.Join(t.TempDir(), "archive")
			wire := testWire(t, key, strings.Repeat("a", 32), "", func(m *manifest) {
				m.RootMiB = tc.global
				m.Projects[0].DiskGiB = tc.disk
			})
			if tc.disk == 0 {
				r, err := unseal(bytes.NewReader(wire), key)
				if err != nil {
					t.Fatal(err)
				}
				plain, err := io.ReadAll(r)
				if err != nil || bytes.Contains(plain, []byte(`"disk_gib"`)) {
					t.Fatalf("missing-field legacy encoding not preserved: %v", err)
				}
			}
			if err := os.WriteFile(arc, wire, 0600); err != nil {
				t.Fatal(err)
			}
			err := importFrom(s, d, key, arc, "restored", "", io.Discard)
			if tc.wantErr != "" {
				if err == nil || !strings.Contains(err.Error(), tc.wantErr) {
					t.Fatalf("got %v; want %q", err, tc.wantErr)
				}
				if _, err := s.Load("restored"); !errors.Is(err, os.ErrNotExist) || len(d.states) != 0 {
					t.Fatalf("inadmissible disk registered or booted: %v", err)
				}
				return
			}
			if err != nil {
				t.Fatal(err)
			}
			p, err := s.Load("restored")
			if err != nil || p.DiskSizeGiB() != 2 || d.diskGiB[p.VM] != 2 {
				t.Fatalf("wrong registry or native capacity: %+v, %v", p, err)
			}
		})
	}
}

func TestMoveDiskMismatchPreservesOwnership(t *testing.T) {
	s, d := registry(t)
	dst, _ := registry(t)
	p := seedProject(t, s, d, "research")
	d.diskGiB[p.VM] = 8 // Registry still declares the legacy 2 GiB size.
	target := filepath.Join(t.TempDir(), "handoff")
	err := exportTo(s, d, make([]byte, 32), p.ID, target, dst.Owner(), false)
	if err == nil || !strings.Contains(err.Error(), "snapshot capacity mismatch") {
		t.Fatalf("expected native disk rejection, got %v", err)
	}
	prior, err := s.Load(p.ID)
	if err != nil || prior.Phase != "stopped" || prior.Destination != "" || prior.Generation != p.Generation {
		t.Fatalf("source was fenced: %+v, %v", prior, err)
	}
	if _, err := os.Stat(target); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("published rejected disk: %v", err)
	}
}
