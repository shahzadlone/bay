package msb

import (
	"bytes"
	"crypto/rand"
	"errors"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"testing"

	"bay.local/bay/internal/core"
)

func TestOfflineColdRoundtrip(t *testing.T) {
	image := os.Getenv("BAY_MSB_TEST_IMAGE")
	if image == "" {
		t.Skip("set BAY_MSB_TEST_IMAGE to an operator-approved local linux/amd64 Docker save tar")
	}
	digest, e := hashFile(image)
	if e != nil {
		t.Fatal(e)
	}
	registry := func() *Driver {
		root := t.TempDir()
		if e := os.Chmod(root, 0700); e != nil {
			t.Fatal(e)
		}
		store, e := core.Open(root)
		if e != nil {
			t.Fatal(e)
		}
		d := &Driver{store.Root}
		i, e := d.setup()
		if e != nil {
			t.Fatal(e)
		}
		t.Cleanup(func() { os.Remove(i.short); os.Remove(filepath.Dir(i.short)) })
		dest := filepath.Join(root, "images", digest+".tar")
		if e = os.Link(image, dest); e != nil {
			src, e := os.Open(image)
			if e != nil {
				t.Fatal(e)
			}
			defer src.Close()
			out, e := os.OpenFile(dest, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
			if e != nil {
				t.Fatal(e)
			}
			_, copyErr := io.Copy(out, src)
			if e = errors.Join(copyErr, out.Close()); e != nil {
				t.Fatal(e)
			}
		}
		if e = d.LoadImage(digest); e != nil {
			t.Fatal(e)
		}
		return d
	}
	src := registry()
	vm, e := core.NewVM()
	if e != nil {
		t.Fatal(e)
	}
	p := core.Project{ID: "pilot", VM: vm, Image: digest, Memory: 384, CPUs: 1, DiskGiB: 4, Network: "off"}
	off := []string{"--no-net"}
	state := func(d *Driver, want string) {
		t.Helper()
		s, e := d.State(vm)
		if e != nil || s != want {
			t.Fatalf("state: %q %v, want %q", s, e, want)
		}
	}
	cleanup := func(d *Driver) {
		t.Cleanup(func() {
			s, e := d.State(vm)
			if e != nil {
				t.Error(e)
				return
			}
			if s == "running" {
				if e = d.Stop(vm); e != nil {
					t.Error(e)
					return
				}
			}
			if s != "missing" {
				if e = d.Remove(vm); e != nil {
					t.Error(e)
				}
			}
		})
	}
	state(src, "missing")
	cleanup(src)
	if e = src.Create(&p, off); e != nil {
		t.Fatal(e)
	}
	state(src, "running")
	data := make([]byte, 3<<20+37)
	if _, e = rand.Read(data); e != nil {
		t.Fatal(e)
	}
	var got, errout bytes.Buffer
	guestFile := "/tmp/bay-stream-probe"
	if e = src.Exec(vm, []string{"tee", guestFile}, bytes.NewReader(data), &got, &errout, false); e != nil || !bytes.Equal(got.Bytes(), data) || errout.Len() != 0 {
		t.Fatalf("binary roundtrip: %v got %d bytes, stderr %q", e, got.Len(), errout.String())
	}
	got.Reset()
	e = src.Exec(vm, []string{"sh", "-c", "printf diagnostic >&2; exit 37"}, nil, &got, &errout, false)
	var exit *exec.ExitError
	if !errors.As(e, &exit) || exit.ExitCode() != 37 || got.Len() != 0 || errout.String() != "diagnostic" {
		t.Fatalf("guest exit/stderr: %v stdout=%q stderr=%q", e, got.String(), errout.String())
	}
	if e = src.Stop(vm); e != nil {
		t.Fatal(e)
	}
	state(src, "stopped")
	if e = src.Start(vm); e != nil {
		t.Fatal(e)
	}
	if e = src.Stop(vm); e != nil {
		t.Fatal(e)
	}
	snap := filepath.Join(src.Root, "cold.msb")
	if e = src.Snapshot(vm, snap); e != nil {
		t.Fatal(e)
	}
	if e = src.ValidateSnapshot(digest, snap, p.DiskSizeGiB()); e != nil {
		t.Fatal(e)
	}
	dst := registry()
	cleanup(dst)
	legacy := p
	legacy.DiskGiB = 0
	if e = dst.Restore(&legacy, snap, off); e == nil {
		t.Fatal("restored 4 GiB archive as a legacy 2 GiB guest")
	}
	state(dst, "missing")
	if e = dst.Restore(&p, snap, off); e != nil {
		t.Fatal(e)
	}
	state(dst, "stopped")
	if e = dst.Start(vm); e != nil {
		t.Fatal(e)
	}
	got.Reset()
	if e = dst.Exec(vm, []string{"cat", guestFile}, nil, &got, &errout, false); e != nil || !bytes.Equal(data, got.Bytes()) {
		t.Fatalf("restored guest bytes: %v (size %d)", e, got.Len())
	}
	if e = dst.Stop(vm); e != nil {
		t.Fatal(e)
	}
	second := filepath.Join(dst.Root, "derived.msb")
	if e = dst.Snapshot(vm, second); e != nil {
		t.Fatal(e)
	}
	if e = dst.ValidateSnapshot(digest, second, p.DiskSizeGiB()); e != nil {
		t.Fatalf("derived disk verification: %v", e)
	}
	if e = dst.Remove(vm); e != nil {
		t.Fatal(e)
	}
	state(dst, "missing")
	state(src, "stopped")
}
