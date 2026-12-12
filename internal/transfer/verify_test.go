package transfer

import (
	"bytes"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestVerifyWithoutRegistry(t *testing.T) {
	dir := t.TempDir()
	key := bytes.Repeat([]byte{11}, 32)
	path := filepath.Join(dir, "key")
	if e := os.WriteFile(path, key, 0600); e != nil {
		t.Fatal(e)
	}
	owner, dest := strings.Repeat("a", 32), strings.Repeat("b", 32)
	backup := testWire(t, key, owner, "", func(m *manifest) {
		p := m.Projects[0]
		p.ID = "bravo"
		m.Projects = append(m.Projects, p)
	})
	badInventory := testWire(t, key, owner, "", func(m *manifest) { m.Objects[0].Digest = hashBytes(nil) })
	for _, tc := range []struct {
		name string
		wire []byte
		want string
	}{
		{"library", backup, `{"kind":"backup","projects":["alpha","bravo"]}`},
		{"move", testWire(t, key, owner, dest, nil), `{"kind":"move","destination_owner":"` + dest + `","projects":["alpha"]}`},
		{"wrong key", testWire(t, make([]byte, 32), owner, "", nil), ""},
		{"bad digest", badInventory, ""},
		{"truncated end", backup[:len(backup)-1], ""},
		{"trailing bytes", append(bytes.Clone(backup), 0), ""},
	} {
		t.Run(tc.name, func(t *testing.T) {
			archive := filepath.Join(dir, "archive")
			if e := os.WriteFile(archive, tc.wire, 0600); e != nil {
				t.Fatal(e)
			}
			var out bytes.Buffer
			err := Verify([]string{"--key", path, archive}, &out)
			if (err == nil) != (tc.want != "") || strings.TrimSpace(out.String()) != tc.want {
				t.Fatalf("error %v; output %q", err, out.String())
			}
		})
	}
}
