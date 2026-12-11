package transfer

import (
	"bytes"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func hashBytes(b []byte) string { return fmt.Sprintf("%x", sha256.Sum256(b)) }
func TestStreamAuthenticatesOrderKeyAndTermination(t *testing.T) {
	key := bytes.Repeat([]byte{7}, 32)
	data := bytes.Repeat([]byte{0, 255, 11, 10, 128, 1, 3, 9}, chunk/4+17)
	var c bytes.Buffer
	w, e := sealTo(&c, key)
	if e != nil {
		t.Fatal(e)
	}
	for off := 0; off < len(data); {
		n := min(17023, len(data)-off)
		if _, e = w.Write(data[off : off+n]); e != nil {
			t.Fatal(e)
		}
		off += n
	}
	if e = w.finish(); e != nil {
		t.Fatal(e)
	}
	read := func(blob, key []byte) ([]byte, error) {
		r, e := unseal(bytes.NewReader(blob), key)
		if e != nil {
			return nil, e
		}
		return io.ReadAll(r)
	}
	wire := c.Bytes()
	plain, e := read(wire, key)
	if e != nil || !bytes.Equal(data, plain) {
		t.Fatalf("binary roundtrip failed: %v", e)
	}
	if bytes.Contains(wire, data[:64]) {
		t.Fatal("plaintext leaked")
	}
	start := len(magic) + 32
	width := 4 + chunk + 16
	reorder := bytes.Clone(wire)
	copy(reorder[start:], wire[start+width:start+2*width])
	copy(reorder[start+width:], wire[start:start+width])
	flip := bytes.Clone(wire)
	flip[start+9] ^= 1
	for _, tc := range []struct {
		name   string
		b, key []byte
	}{
		{"wrong key", wire, make([]byte, 32)}, {"modified ciphertext", flip, key}, {"reordered frames", reorder, key}, {"no terminator", wire[:len(wire)-20], key}, {"partial tag", wire[:len(wire)-1], key}, {"partial body", wire[:start+100], key}, {"trailing data", append(bytes.Clone(wire), 0), key},
	} {
		t.Run(tc.name, func(t *testing.T) {
			if _, e := read(tc.b, tc.key); e == nil {
				t.Fatal("accepted invalid encrypted stream")
			}
		})
	}
}

func testWire(t *testing.T, key []byte, src, dest string, alter func(*manifest)) []byte {
	t.Helper()
	var b bytes.Buffer
	w, e := sealTo(&b, key)
	if e != nil {
		t.Fatal(e)
	}
	m := newManifest(src, dest)
	im := []byte("fixture-image-binary\x00\xff")
	disk := []byte("fixture-disk-binary\x00\xff")
	for _, part := range []struct {
		k byte
		b []byte
	}{{image, im}, {snapshot, disk}} {
		o, e := writeObject(w, part.k, int64(len(part.b)), bytes.NewReader(part.b), "")
		if e != nil {
			t.Fatal(e)
		}
		m.Objects = append(m.Objects, o)
	}
	m.Projects = []portable{{ID: "alpha", Generation: 9, Memory: 768, CPUs: 1, Cwd: "/work/repo/sub", Image: hashBytes(im), Snapshot: hashBytes(disk), Conversation: "chosen", EntryKind: "exec", Entry: []string{"/bin/sh", "-i"}}}
	if alter != nil {
		alter(&m)
	}
	v, e := json.Marshal(m)
	if e != nil {
		t.Fatal(e)
	}
	if e = header(w, metadata, int64(len(v))); e != nil {
		t.Fatal(e)
	}
	if _, e = w.Write(v); e != nil {
		t.Fatal(e)
	}
	if e = w.finish(); e != nil {
		t.Fatal(e)
	}
	return b.Bytes()
}
func TestManifestDependencyAndPathBoundary(t *testing.T) {
	key := make([]byte, 32)
	owner := strings.Repeat("a", 32)
	cases := map[string]func(*manifest){"missing profile": func(m *manifest) { m.Projects[0].Applied = hashBytes([]byte("absent")) }, "missing base": func(m *manifest) { m.Projects[0].Image = hashBytes([]byte("wrong")) }, "object size": func(m *manifest) { m.Objects[0].Size++ }, "object digest": func(m *manifest) { m.Objects[0].Digest = hashBytes(nil) }, "project traversal": func(m *manifest) { m.Projects[0].ID = "../alpha" }, "cwd escape": func(m *manifest) { m.Projects[0].Cwd = "/work/repo/../../etc" }, "host binding": func(m *manifest) { m.Projects[0].Repo = "file:///tmp/secret" }, "remote auth": func(m *manifest) { m.Projects[0].Repo = "https://secret@invalid.example/repo" }, "inherited network": func(m *manifest) { m.Network = "balanced" }, "oversize CPU": func(m *manifest) { m.Projects[0].CPUs = 100 }, "duplicate ID": func(m *manifest) { m.Projects = append(m.Projects, m.Projects[0]) }}
	for name, alter := range cases {
		t.Run(name, func(t *testing.T) {
			b := testWire(t, key, owner, "", alter)
			if _, e := readArchive(bytes.NewReader(b), key, t.TempDir()); e == nil {
				t.Fatal("accepted invalid authenticated manifest")
			}
		})
	}
}
func TestKeyRejectsSharedAndIndirectFiles(t *testing.T) {
	dir := t.TempDir()
	key := filepath.Join(dir, "key")
	if e := os.WriteFile(key, make([]byte, 32), 0600); e != nil {
		t.Fatal(e)
	}
	link := filepath.Join(dir, "link")
	if e := os.Symlink(key, link); e != nil {
		t.Fatal(e)
	}
	if _, e := operatorKey(link); e == nil {
		t.Fatal("accepted symlink key")
	}
	if e := os.Chmod(key, 0644); e != nil {
		t.Fatal(e)
	}
	if _, e := operatorKey(key); e == nil {
		t.Fatal("accepted world-readable key")
	}
}

func TestNativeSelectionArchiveBoundary(t *testing.T) {
	const active = "643d2a1b-e0b2-4224-ae68-9a5591b84a5e"
	const other = "7d5a0960-cde7-41c8-98d9-f6be8096caa1"
	key := make([]byte, 32)
	cases := []struct {
		name           string
		sessions, dirs nativeMap
		ok             bool
	}{
		{"legacy active only", nil, nil, true},
		{"conflicting active UUID", nativeMap{"omp": other}, nil, false},
		{"unknown adapter", nativeMap{"not-a-harness": other}, nil, false},
		{"argument as UUID", nativeMap{"pi": "--session-folder"}, nil, false},
		{"conflicting active cwd", nil, nativeMap{"omp": "/work/repo/other"}, false},
		{"inactive path escape", nil, nativeMap{"pi": "/work/repo/../private"}, false},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			wire := testWire(t, key, strings.Repeat("a", 32), "", func(m *manifest) {
				p := &m.Projects[0]
				p.EntryKind = "omp"
				p.Entry = argumentList{"omp"}
				p.Conversation = active
				p.Conversations = tc.sessions
				p.EntryCwds = tc.dirs
			})
			a, err := readArchive(bytes.NewReader(wire), key, t.TempDir())
			if !tc.ok {
				if err == nil {
					t.Fatal("accepted unsafe or ambiguous native selection")
				}
				return
			}
			if err != nil {
				t.Fatal(err)
			}
			p := a.Projects[0].project("recovered", "bay-recovered", a.Source, 1)
			if p.Conversation != active || p.Conversations != nil || p.EntryCwds != nil {
				t.Fatalf("legacy selection changed: %+v", p)
			}
		})
	}
}
