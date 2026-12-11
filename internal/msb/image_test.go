package msb

import (
	"archive/tar"
	"os"
	"path/filepath"
	"testing"
)

func TestRejectUnsafeImageMembers(t *testing.T) {
	for _, tc := range []struct {
		name, tag string
		extra     *tar.Header
	}{
		{"reserved image alias", "bay.invalid/local:other", nil},
		{"escaping member", "operator:test", &tar.Header{Name: "../outside", Mode: 0600, Typeflag: tar.TypeReg}},
		{"linked layer", "operator:test", &tar.Header{Name: "linked", Mode: 0600, Typeflag: tar.TypeSymlink, Linkname: "layer.tar"}},
	} {
		t.Run(tc.name, func(t *testing.T) {
			name := filepath.Join(t.TempDir(), "image.tar")
			f, e := os.Create(name)
			if e != nil {
				t.Fatal(e)
			}
			w := tar.NewWriter(f)
			for _, file := range []struct{ name, data string }{{"manifest.json", `[{"Config":"config.json","Layers":["layer.tar"],"RepoTags":["` + tc.tag + `"]}]`}, {"config.json", "{}"}, {"layer.tar", ""}} {
				if e = w.WriteHeader(&tar.Header{Name: file.name, Size: int64(len(file.data)), Mode: 0600}); e != nil {
					t.Fatal(e)
				}
				if _, e = w.Write([]byte(file.data)); e != nil {
					t.Fatal(e)
				}
			}
			if tc.extra != nil {
				if e = w.WriteHeader(tc.extra); e != nil {
					t.Fatal(e)
				}
			}
			if e = w.Close(); e != nil {
				t.Fatal(e)
			}
			if e = f.Close(); e != nil {
				t.Fatal(e)
			}
			if e = checkImage(name); e == nil {
				t.Fatalf("accepted %s", tc.name)
			}
		})
	}
}
