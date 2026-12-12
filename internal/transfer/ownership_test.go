package transfer

import (
	"bytes"
	"errors"
	"io"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"bay.local/bay/internal/core"
)

// Only the native driver boundary is injected here: faults occur at native
// create and output publication. The actual crypto, files, locks, fsyncs,
// receipts, and summaries are exercised in private per-test registries.
type faultDisk struct {
	store   *core.Store
	states  map[string]string
	diskGiB map[string]int
	onSnap  func() error
	crash   bool
	removes []string
}

var fixtureDisk = []byte("fixture-disk-binary\x00\xff")

func fixtureDiskFor(gib int) []byte {
	if gib == 2 {
		return fixtureDisk
	}
	return append(bytes.Clone(fixtureDisk), byte(gib))
}

func (d *faultDisk) State(vm string) (string, error) {
	if s := d.states[vm]; s != "" {
		return s, nil
	}
	return "missing", nil
}
func (d *faultDisk) Snapshot(vm, path string) error {
	if d.states[vm] != "stopped" {
		return errors.New("not cold")
	}
	if d.onSnap != nil {
		if e := d.onSnap(); e != nil {
			return e
		}
	}
	return os.WriteFile(path, fixtureDiskFor(d.diskGiB[vm]), 0600)
}
func (d *faultDisk) ValidateSnapshot(imageDigest, path string, diskGiB int) error {
	if !core.ValidDigest(imageDigest) {
		return errors.New("wrong image")
	}
	b, e := os.ReadFile(path)
	if e != nil {
		return e
	}
	if (diskGiB != 2 && diskGiB != 4 && diskGiB != 8) || !bytes.Equal(b, fixtureDiskFor(diskGiB)) {
		return errors.New("snapshot capacity mismatch")
	}
	return nil
}
func (d *faultDisk) LoadImage(digest string) error {
	return verifyImage(filepath.Join(d.store.Root, "images", digest+".tar"), digest)
}
func (d *faultDisk) Restore(p *core.Project, path string, extra []string) error {
	if p.Network != "off" || !slices.Equal(extra, []string{"--no-net"}) {
		return errors.New("unexpected grants")
	}
	if d.states[p.VM] != "" {
		return errors.New("would overwrite native disk")
	}
	if e := d.ValidateSnapshot(p.Image, path, p.DiskSizeGiB()); e != nil {
		return e
	}
	d.diskGiB[p.VM] = p.DiskSizeGiB()
	d.states[p.VM] = "running"
	if d.crash {
		return errors.New("interrupted during native restore")
	}
	d.states[p.VM] = "stopped"
	return nil
}
func (d *faultDisk) Stop(vm string) error {
	if d.states[vm] != "running" {
		return errors.New("not running")
	}
	d.states[vm] = "stopped"
	return nil
}
func (d *faultDisk) Remove(vm string) error {
	if d.states[vm] != "stopped" {
		return errors.New("refuse unsafe remove")
	}
	d.removes = append(d.removes, vm)
	delete(d.states, vm)
	return nil
}
func registry(t *testing.T) (*core.Store, *faultDisk) {
	t.Helper()
	s, e := core.Open(filepath.Join(t.TempDir(), "bay"))
	if e != nil {
		t.Fatal(e)
	}
	return s, &faultDisk{store: s, states: map[string]string{}, diskGiB: map[string]int{}}
}
func seedProject(t *testing.T, s *core.Store, d *faultDisk, id string) *core.Project {
	t.Helper()
	b := []byte("fixture-image-binary\x00\xff")
	p := &core.Project{Version: 1, ID: id, Generation: 14, Owner: s.Owner(), VM: "bay-" + id, Image: hashBytes(b), Memory: 768, CPUs: 1, Cwd: "/work/repo/sub", Conversation: "chosen", EntryKind: "shell", Entry: []string{"/bin/sh"}, Phase: "stopped", Network: "balanced", Binding: "/local/not-portable"}
	if e := os.WriteFile(filepath.Join(s.Root, "images", p.Image+".tar"), b, 0600); e != nil {
		t.Fatal(e)
	}
	if e := s.Save(p); e != nil {
		t.Fatal(e)
	}
	d.states[p.VM] = "stopped"
	d.diskGiB[p.VM] = 2
	return p
}

func TestInterruptedMoveNeverReopensSourceOrRetargets(t *testing.T) {
	src, ds := registry(t)
	dst, dd := registry(t)
	other, do := registry(t)
	before := seedProject(t, src, ds, "alpha")
	before.DiskGiB = 4
	ds.diskGiB[before.VM] = 4
	if err := src.Save(before); err != nil {
		t.Fatal(err)
	}
	key := bytes.Repeat([]byte{71}, 32)
	dir := t.TempDir()
	lost := filepath.Join(dir, "existing")
	ds.onSnap = func() error { return os.WriteFile(lost, []byte("keep"), 0600) }
	if e := exportTo(src, ds, key, "alpha", lost, dst.Owner(), false); !errors.Is(e, os.ErrExist) {
		t.Fatalf("expected publication collision, got %v", e)
	}
	content, e := os.ReadFile(lost)
	if e != nil || string(content) != "keep" {
		t.Fatal("existing output was changed")
	}
	retired, e := src.Load("alpha")
	if e != nil || retired.Phase != "retired" || retired.Destination != dst.Owner() || retired.Generation != before.Generation+1 {
		t.Fatalf("unsafe source state after publication failure: %+v %v", retired, e)
	}
	ds.onSnap = nil
	arc := filepath.Join(dir, "moved")
	for _, to := range []string{"", other.Owner()} {
		if e = exportTo(src, ds, key, "alpha", arc, to, false); e == nil {
			t.Fatal("retired writer was retargeted/copied as backup")
		}
	}
	if e = exportTo(src, ds, key, "alpha", arc, dst.Owner(), false); e != nil {
		t.Fatal(e)
	}
	if e = importFrom(other, do, key, arc, "", "", io.Discard); e == nil {
		t.Fatal("wrong destination accepted move")
	}
	if e = importFrom(dst, dd, key, arc, "other", "", io.Discard); e == nil {
		t.Fatal("move converted into extra writer")
	}
	dd.crash = true
	if e = importFrom(dst, dd, key, arc, "", "", io.Discard); e == nil {
		t.Fatal("interruption unexpectedly succeeded")
	}
	pending, e := dst.Load("alpha")
	if e != nil || pending.Phase != "importing" {
		t.Fatalf("interruption released registration: %+v %v", pending, e)
	}
	if dd.states[pending.VM] != "running" {
		t.Fatal("fault not reached")
	}
	dd.states["bay-unrelated"] = "running"
	dd.crash = false
	if e = importFrom(dst, dd, key, arc, "", "", io.Discard); e != nil {
		t.Fatal(e)
	}
	result, e := dst.Load("alpha")
	if e != nil {
		t.Fatal(e)
	}
	if result.DiskSizeGiB() != 4 || dd.diskGiB[result.VM] != 4 {
		t.Fatalf("lost disk capacity on handoff: %+v", result)
	}
	if result.Phase != "stopped" || result.Owner != dst.Owner() || result.Generation != retired.Generation || result.VM != pending.VM || result.Network != "off" || result.Binding != "" || result.Cwd != before.Cwd || result.Conversation != before.Conversation || !slices.Equal(result.Entry, before.Entry) {
		t.Fatalf("incorrect handoff registration: %+v", result)
	}
	if !slices.Equal(dd.removes, []string{pending.VM}) || dd.states["bay-unrelated"] != "running" {
		t.Fatal("modified unrelated native disk")
	}
	if e = importFrom(dst, dd, key, arc, "", "", io.Discard); e == nil {
		t.Fatal("accepted consumed handoff")
	}
}
func TestBackupRequiresExplicitIndependentIdentity(t *testing.T) {
	s, d := registry(t)
	seedProject(t, s, d, "alpha")
	for id, gib := range map[string]int{"beta": 4, "gamma": 8} {
		p := seedProject(t, s, d, id)
		p.DiskGiB = gib
		d.diskGiB[p.VM] = gib
		if err := s.Save(p); err != nil {
			t.Fatal(err)
		}
	}
	key := bytes.Repeat([]byte{2}, 32)
	arc := filepath.Join(t.TempDir(), "lib")
	if e := exportTo(s, d, key, "", arc, "", true); e != nil {
		t.Fatal(e)
	}
	if e := importFrom(s, d, key, arc, "", "", io.Discard); e == nil {
		t.Fatal("accepted implicit library writers")
	}
	dst, dd := registry(t)
	seedProject(t, dst, dd, "copy-beta")
	if e := importFrom(dst, dd, key, arc, "", "copy-", io.Discard); e == nil {
		t.Fatal("accepted colliding library member")
	}
	if _, e := dst.Load("copy-alpha"); !errors.Is(e, os.ErrNotExist) {
		t.Fatal("started import before checking all collisions")
	}
	if e := importFrom(dst, dd, key, arc, "", "safe-", io.Discard); e != nil {
		t.Fatal(e)
	}
	for id, gib := range map[string]int{"safe-alpha": 2, "safe-beta": 4, "safe-gamma": 8} {
		p, e := dst.Load(id)
		if e != nil || p.Generation != 1 || p.Owner != dst.Owner() || p.Network != "off" || p.Binding != "" || p.Phase != "stopped" {
			t.Fatalf("incorrect fork: %+v %v", p, e)
		}
		if p.DiskSizeGiB() != gib || dd.diskGiB[p.VM] != gib {
			t.Fatalf("incorrect library member capacity for %s: registry=%d, native=%d; want %d", id, p.DiskSizeGiB(), dd.diskGiB[p.VM], gib)
		}
	}
}
type interruptedOutput struct{}

func (interruptedOutput) Write([]byte) (int, error) { return 0, io.ErrClosedPipe }

type retryDisk struct {
	*faultDisk
	unreadable string
	loads      int
}

func (d *retryDisk) State(vm string) (string, error) {
	if vm == d.unreadable {
		return "", io.ErrUnexpectedEOF
	}
	return d.faultDisk.State(vm)
}

func (d *retryDisk) LoadImage(digest string) error {
	d.loads++
	return d.faultDisk.LoadImage(digest)
}

func TestPartialLibraryChecksVerifiedMembers(t *testing.T) {
	src, ds := registry(t)
	seedProject(t, src, ds, "alpha")
	seedProject(t, src, ds, "beta")
	key := bytes.Repeat([]byte{4}, 32)
	arc := filepath.Join(t.TempDir(), "library")
	if err := exportTo(src, ds, key, "", arc, "", true); err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct {
		phase, native string
		healthy       bool
	}{
		{"running", "running", true},
		{"stopped", "missing", false},
		{"running", "stopped", false},
		{"stopped", "running", false},
		{"stopped", "unreadable", false},
		{"importing", "running", false},
		{"importing", "stopped", true},
	} {
		t.Run(tc.phase+"-"+tc.native, func(t *testing.T) {
			dst, disk := registry(t)
			d := &retryDisk{faultDisk: disk}
			if err := importFrom(dst, d, key, arc, "", "copy-", interruptedOutput{}); !errors.Is(err, io.ErrClosedPipe) {
				t.Fatalf("expected interruption after first commit: %v", err)
			}
			p, err := dst.Load("copy-alpha")
			if err != nil {
				t.Fatal(err)
			}
			p.Phase = tc.phase
			if err := dst.Save(p); err != nil {
				t.Fatal(err)
			}
			switch tc.native {
			case "missing":
				delete(d.states, p.VM)
			case "unreadable":
				d.unreadable = p.VM
			default:
				d.states[p.VM] = tc.native
			}
			before, count, loads := d.states[p.VM], len(d.states), d.loads
			err = importFrom(dst, d, key, arc, "", "copy-", io.Discard)
			if d.states[p.VM] != before || len(d.removes) != 0 {
				t.Fatal("retry changed verified disk")
			}
			second, loadErr := dst.Load("copy-beta")
			if tc.healthy {
				if err != nil || loadErr != nil || d.states[second.VM] != "stopped" {
					t.Fatalf("healthy retry did not finish second restore: %v, %v", err, loadErr)
				}
				first, err := dst.Load(p.ID)
				if err != nil || first.VM != p.VM || first.Phase != before {
					t.Fatalf("retry did not preserve verified member: %+v, %v", first, err)
				}
				d.unreadable = p.VM
				if err = importFrom(dst, d, key, arc, "", "copy-", io.Discard); err == nil || !strings.Contains(err.Error(), "already imported") {
					t.Fatalf("completed library should collide without inspecting disks: %v", err)
				}
				return
			}
			if err == nil || !strings.Contains(err.Error(), p.ID) || (tc.native == "unreadable" && !errors.Is(err, io.ErrUnexpectedEOF)) {
				t.Fatalf("expected verified member error, got %v", err)
			}
			if !errors.Is(loadErr, os.ErrNotExist) || len(d.states) != count || d.loads != loads {
				t.Fatal("retry started new import work before refusing")
			}
			if _, err := os.Stat(filepath.Join(dst.Root, "transfer-receipts", "copy-beta.json")); !errors.Is(err, os.ErrNotExist) {
				t.Fatalf("unexpected second receipt: %v", err)
			}
			got, err := dst.Load(p.ID)
			if err != nil || got.Phase != tc.phase || got.VM != p.VM {
				t.Fatalf("changed verified registration: %+v, %v", got, err)
			}
		})
	}
}

func TestInterruptedImportRefusesUnrelatedArchive(t *testing.T) {
	s, d := registry(t)
	key := bytes.Repeat([]byte{8}, 32)
	dir := t.TempDir()
	from := strings.Repeat("a", 32)
	arc := filepath.Join(dir, "one")
	newArc := filepath.Join(dir, "two")
	if e := os.WriteFile(arc, testWire(t, key, from, s.Owner(), nil), 0600); e != nil {
		t.Fatal(e)
	}
	if e := os.WriteFile(newArc, testWire(t, key, from, s.Owner(), func(m *manifest) { m.Projects[0].Generation++ }), 0600); e != nil {
		t.Fatal(e)
	}
	d.crash = true
	if e := importFrom(s, d, key, arc, "", "", io.Discard); e == nil {
		t.Fatal("fault not reached")
	}
	p, e := s.Load("alpha")
	if e != nil {
		t.Fatal(e)
	}
	if e = importFrom(s, d, key, newArc, "", "", io.Discard); e == nil {
		t.Fatal("replaced importing generation")
	}
	if len(d.removes) != 0 || d.states[p.VM] != "running" {
		t.Fatal("wrong archive modified reserved disk")
	}
}

func TestUnfinishedReplacementCannotBeExportedOrFenced(t *testing.T) {
	s, d := registry(t)
	dst, _ := registry(t)
	before := seedProject(t, s, d, "alpha")
	if err := os.WriteFile(filepath.Join(s.Root, "projects", "alpha.swap"), []byte("{}"), 0600); err != nil {
		t.Fatal(err)
	}
	arc := filepath.Join(t.TempDir(), "rejected")
	for _, to := range []string{"", dst.Owner()} {
		if err := exportTo(s, d, make([]byte, 32), "alpha", arc, to, false); err == nil || !strings.Contains(err.Error(), "bay repair alpha") {
			t.Fatalf("expected repair instruction; got %v", err)
		}
		if _, err := os.Stat(arc); !errors.Is(err, os.ErrNotExist) {
			t.Fatal("published ambiguous cold disk")
		}
	}
	after, err := s.Load("alpha")
	if err != nil || after.Phase != "stopped" || after.Destination != "" || after.Generation != before.Generation {
		t.Fatalf("unsafe retirement: %+v, %v", after, err)
	}
}
