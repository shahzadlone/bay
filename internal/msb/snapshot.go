package msb

import (
	"archive/tar"
	"context"
	"crypto/sha256"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"time"

	"bay.local/bay/internal/core"
)

var snapID = regexp.MustCompile(`^snap_[0-9a-f]{32}$`)
var layerID = regexp.MustCompile(`^layer_[0-9a-f]{32}$`)
var blake3ID = regexp.MustCompile(`^blake3:[0-9a-f]{64}$`)

type layerDesc struct {
	ID      string `json:"layer_id"`
	Backing *string
	Format  string
	Size    int64 `json:"virtual_size"`
	Payload struct {
		Kind      string `json:"file_kind"`
		Integrity struct {
			Algorithm, Root string
			LeafSize        int   `json:"leaf_size"`
			LogicalSize     int64 `json:"logical_size"`
		}
	}
}
type descriptor struct {
	Schema, Scope string
	ID            string `json:"snapshot_id"`
	Parent        *string
	Requires      []string
	Extensions    map[string]json.RawMessage
	Capture       struct {
		Consistency string
		Time        string  `json:"created_at"`
		Checkpoint  *string `json:"source_checkpoint"`
		Lineage     string  `json:"source_lineage"`
	}
	Image struct {
		Reference string
		Digest    string `json:"manifest_digest"`
	}
	Root  struct{ Layout string } `json:"root_disk"`
	State struct {
		Kind, Filesystem, Head string
		Format                 string `json:"disk_format"`
		Size                   int64  `json:"virtual_size"`
		Layers                 []layerDesc
	}
}

func (d descriptor) members(ref, id string) (map[string]bool, error) {
	if d.Schema != "microsandbox.snapshot/1" || d.Scope != "file" || !snapID.MatchString(d.ID) || (d.Parent != nil && !snapID.MatchString(*d.Parent)) || len(d.Requires) != 0 || len(d.Extensions) != 0 || d.Image.Reference != ref || d.Image.Digest != id || d.Root.Layout != "managed" || d.State.Kind != "file" || d.State.Filesystem != "ext4" || d.State.Size != rootBytes || len(d.State.Layers) == 0 || len(d.State.Layers) > 64 {
		return nil, errors.New("snapshot is not an independent Bay disk on the enrolled image")
	}
	files := map[string]bool{}
	var prev string
	for idx, l := range d.State.Layers {
		if !layerID.MatchString(l.ID) || l.Size != rootBytes || l.Payload.Kind != "regular" || (idx == 0 && (l.Format != "raw" || l.Backing != nil)) || (idx != 0 && (l.Format != "qcow2" || l.Backing == nil || *l.Backing != prev)) {
			return nil, errors.New("unexpected snapshot layer graph")
		}
		integrity := l.Payload.Integrity
		if integrity.Algorithm != "msb-file-merkle-blake3-v1" || !blake3ID.MatchString(integrity.Root) || integrity.LeafSize != 65536 || integrity.LogicalSize <= 0 || integrity.LogicalSize > rootBytes+64*mib || (l.Format == "raw" && integrity.LogicalSize != rootBytes) {
			return nil, errors.New("snapshot layer lacks expected native integrity record")
		}
		p := "layers/" + l.ID + "." + l.Format
		if _, ok := files[p]; ok {
			return nil, errors.New("duplicate snapshot layer")
		}
		files[p] = false
		prev = l.ID
	}
	if prev != d.State.Head || d.State.Format != d.State.Layers[len(d.State.Layers)-1].Format {
		return nil, errors.New("invalid disk head")
	}
	return files, nil
}
func validateTar(r io.Reader, ref, id string) error {
	t := tar.NewReader(r)
	var d descriptor
	h, e := t.Next()
	if e != nil {
		return e
	}
	if h.Typeflag != tar.TypeReg || h.Size <= 0 || h.Size > 1<<20 {
		return errors.New("expected leading snapshot descriptor")
	}
	descriptorName := h.Name
	hash := sha256.New()
	dec := json.NewDecoder(io.TeeReader(t, hash))
	dec.DisallowUnknownFields()
	if e = dec.Decode(&d); e != nil {
		return e
	}
	if dec.Decode(new(any)) != io.EOF {
		return errors.New("trailing snapshot descriptor data")
	}
	files, e := d.members(ref, id)
	if e != nil {
		return e
	}
	if descriptorName != "snapshots/"+d.ID+"/snapshot.json" {
		return errors.New("invalid descriptor path")
	}
	for {
		h, e = t.Next()
		if e != nil {
			return e
		}
		if h.Name == "archive.json" {
			break
		}
		seen, ok := files[h.Name]
		if !ok || seen || (h.Typeflag != tar.TypeGNUSparse && h.Typeflag != tar.TypeReg) || h.Size < 0 || h.Size > rootBytes+64*mib {
			return fmt.Errorf("unexpected snapshot payload %q", h.Name)
		}
		files[h.Name] = true
	}
	if h.Typeflag != tar.TypeReg || h.Size < 0 || h.Size > 8<<20 {
		return errors.New("invalid snapshot archive manifest")
	}
	var a struct {
		Schema, Head, Completeness string
		Members                    []struct {
			ID     string `json:"snapshot_id"`
			Path   string `json:"descriptor_path"`
			Digest string `json:"descriptor_digest"`
		}
		Entries []struct {
			Path, Kind string
			Owner      string `json:"owner_snapshot"`
			Included   bool
		}
		Extensions map[string]json.RawMessage
		Requires   []string
	}
	b, e := io.ReadAll(t)
	if e != nil {
		return e
	}
	if e = json.Unmarshal(b, &a); e != nil {
		return e
	}
	if a.Schema != "microsandbox.snapshot-archive/1" || a.Head != d.ID || a.Completeness != "boot-complete" || len(a.Members) != 1 || a.Members[0].ID != d.ID || a.Members[0].Path != descriptorName || a.Members[0].Digest != fmt.Sprintf("sha256:%x", hash.Sum(nil)) || len(a.Extensions) != 0 || len(a.Requires) != 1 || a.Requires[0] != "msb-archive-member-blake3-v1" {
		return errors.New("unsupported or inconsistent snapshot archive manifest")
	}
	files[descriptorName] = true
	for _, entry := range a.Entries {
		if !files[entry.Path] || !entry.Included || entry.Owner != d.ID || (entry.Path == descriptorName && entry.Kind != "snapshot-descriptor") || (entry.Path != descriptorName && entry.Kind != "file-payload") {
			return errors.New("inconsistent snapshot archive members")
		}
		delete(files, entry.Path)
	}
	if len(files) != 0 {
		return errors.New("missing snapshot members")
	}
	if _, e = t.Next(); e != io.EOF {
		return errors.New("unexpected trailing snapshot member")
	}
	return nil
}
func validateArchive(path, ref, id string) error {
	f, e := os.Open(path)
	if e != nil {
		return e
	}
	defer f.Close()
	s, e := f.Stat()
	if e != nil {
		return e
	}
	if !s.Mode().IsRegular() || s.Size() > 8<<30 {
		return errors.New("invalid snapshot input file")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 3*time.Minute)
	defer cancel()
	cmd := exec.CommandContext(ctx, "/usr/bin/zstd", "-dqc", "-M128MB")
	cmd.Env = []string{"PATH=/usr/bin:/bin"}
	cmd.Stdin = f
	out, e := cmd.StdoutPipe()
	if e != nil {
		return e
	}
	if e = cmd.Start(); e != nil {
		return e
	}
	// GNU sparse members encode holes compactly; cap decompressed tar bytes,
	// not a sum of all logical disk sizes across snapshot generations.
	e = validateTar(io.LimitReader(out, 8<<30), ref, id)
	if e == nil {
		_, e = io.CopyN(io.Discard, out, 1)
		if e == io.EOF {
			e = nil
		} else if e == nil {
			e = errors.New("data after tar terminator")
		}
	}
	if e != nil {
		cancel()
	}
	return errors.Join(e, cmd.Wait())
}

// ValidateSnapshot checks the cold snapshot's contents and cached base before
// a transfer registers a destination or gives up ownership on the source.
func (d *Driver) ValidateSnapshot(imageDigest, path string) error {
	if !core.ValidDigest(imageDigest) || !filepath.IsAbs(path) {
		return errors.New("invalid snapshot base digest or path")
	}
	i, err := d.setup()
	if err != nil {
		return err
	}
	id, err := i.cached(imageDigest)
	if err != nil {
		return err
	}
	if err = validateArchive(path, imageRef(imageDigest), id); err != nil {
		return err
	}
	// Verify with MSB's own Merkle implementation, but never install an
	// unverified group or a conflicting checkpoint ID into the user's registry.
	temp, err := os.MkdirTemp(filepath.Join(i.base, "tmp"), "verify-")
	if err != nil {
		return err
	}
	verify := func() error {
		scratch := i
		scratch.short = temp
		if _, e := scratch.run("--local", "snapshot", "import", "bay-check", "--file", path, "--maximum-disk-bytes", "10737418240"); e != nil {
			return e
		}
		_, e := scratch.run("--local", "snapshot", "verify", "bay-check", "--all")
		return e
	}
	return errors.Join(verify(), os.RemoveAll(temp))
}

func (d *Driver) Snapshot(vm, path string) error {
	if e := validVM(vm); e != nil {
		return e
	}
	if !filepath.IsAbs(path) {
		return errors.New("snapshot output must be absolute")
	}
	i, e := d.setup()
	if e != nil {
		return e
	}
	s, e := i.state(vm)
	if e != nil {
		return e
	}
	if s != "stopped" {
		return fmt.Errorf("cold snapshot requires stopped sandbox, got %s", s)
	}
	_, e = i.run("--local", "snapshot", "create", "--quiet", "--sandbox", vm, "--integrity", "--output", path)
	return e
}
