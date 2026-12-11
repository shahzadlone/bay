package transfer

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math"
	"os"
	"path/filepath"
	"slices"

	"bay.local/bay/internal/core"
	"bay.local/bay/internal/policy"
	"bay.local/bay/internal/profile"
)

type backend interface {
	State(vm string) (string, error)
	Snapshot(vm, path string) error
	ValidateSnapshot(imageDigest, path string, diskGiB int) error
	LoadImage(digest string) error
	Restore(p *core.Project, path string, extra []string) error
	Stop(vm string) error
	Remove(vm string) error
}

// All multi-ID operations take catalog then sorted project locks. No public
// lifecycle transition can run between the cold check and the writer fence.
func lockIDs(s *core.Store, ids []string) (func(), error) {
	order := slices.Clone(ids)
	slices.Sort(order)
	var locks []func()
	release := func() {
		for i := len(locks) - 1; i >= 0; i-- {
			locks[i]()
		}
	}
	for i, id := range order {
		if i > 0 && id == order[i-1] {
			release()
			return nil, errors.New("duplicate target ID")
		}
		u, e := s.Lock(id)
		if e != nil {
			release()
			return nil, e
		}
		locks = append(locks, u)
	}
	return release, nil
}
func exportIDs(s *core.Store, id string, all bool) ([]string, func(), error) {
	catalog, e := s.CatalogLock()
	if e != nil {
		return nil, nil, e
	}
	defer catalog()
	ids := []string{id}
	if all {
		ps, e := s.List()
		if e != nil {
			return nil, nil, e
		}
		ids = nil
		for _, p := range ps {
			if p.Parent != "" || p.Phase == "retired" {
				continue
			}
			ids = append(ids, p.ID)
		}
	}
	if len(ids) == 0 || len(ids) > maxProjects {
		return nil, nil, errors.New("select 1 to 256 projects")
	}
	unlock, e := lockIDs(s, ids)
	return ids, unlock, e
}
func portableProject(p *core.Project, gen uint64) portable {
	cwd := p.Cwd
	if cwd == "" {
		cwd = "/work/repo"
	}
	return portable{ID: p.ID, Generation: gen, Image: p.Image, Applied: p.Applied, Wanted: p.Profile, Memory: p.Memory, CPUs: p.CPUs, DiskGiB: p.DiskGiB, Cwd: cwd, Repo: p.Repo, Revision: p.Revision, Conversation: p.Conversation, Conversations: p.Conversations, EntryCwds: p.EntryCwds, EntryKind: p.EntryKind, Entry: p.Entry}
}
func handoffGeneration(p *core.Project, dest string) (uint64, error) {
	if p.Parent != "" {
		return 0, errors.New("workers cannot be exported")
	}
	if p.Phase == "retired" && dest != "" && p.Destination == dest {
		return p.Generation, nil
	}
	if p.Phase != "stopped" || p.Destination != "" {
		return 0, fmt.Errorf("%s is %s: stop before export; retired moves can only retry their original destination", p.ID, p.Phase)
	}
	if dest != "" {
		if p.Generation == math.MaxUint64 {
			return 0, errors.New("handoff generation exhausted")
		}
		return p.Generation + 1, nil
	}
	return p.Generation, nil
}
func exportTo(s *core.Store, d backend, key []byte, id, target, dest string, all bool) error {
	if dest != "" && (all || !validHex(dest, 32) || dest == s.Owner()) {
		return errors.New("move requires one project and a distinct destination registry owner")
	}
	if _, e := os.Lstat(target); e == nil {
		return fmt.Errorf("output already exists: %s", target)
	} else if !errors.Is(e, os.ErrNotExist) {
		return e
	}
	ids, unlock, e := exportIDs(s, id, all)
	if e != nil {
		return e
	}
	defer unlock()
	m := newManifest(s.Owner(), dest)
	var moving *core.Project
	sources := make([]*core.Project, len(ids))
	for i, id := range ids {
		if _, e := os.Lstat(filepath.Join(s.Root, "projects", id+".swap")); e == nil {
			return fmt.Errorf("%s: interrupted disk replacement; run bay repair %s before transfer", id, id)
		} else if !errors.Is(e, os.ErrNotExist) {
			return e
		}
		p, e := s.Load(id)
		if e != nil {
			return e
		}
		gen, e := handoffGeneration(p, dest)
		if e != nil {
			return e
		}
		state, e := d.State(p.VM)
		if e != nil {
			return e
		}
		if state != "stopped" {
			return fmt.Errorf("%s: cold snapshot requires a stopped disk, found %s", id, state)
		}
		sources[i] = p
		m.Projects = append(m.Projects, portableProject(p, gen))
		if dest != "" {
			moving = p
		}
	}
	temp, e := os.MkdirTemp(s.Root, ".cold-disk-")
	if e != nil {
		return e
	}
	defer os.RemoveAll(temp)
	dir := filepath.Dir(target)
	f, e := os.CreateTemp(dir, ".bay-sealed-")
	if e != nil {
		return e
	}
	defer os.Remove(f.Name())
	defer f.Close()
	w, e := sealTo(f, key)
	if e != nil {
		return e
	}
	seen := make(map[string]bool)
	for i := range m.Projects {
		p := &m.Projects[i]
		if !seen[objKey(image, p.Image)] {
			o, e := fileObject(w, image, filepath.Join(s.Root, "images", p.Image+".tar"), p.Image)
			if e != nil {
				return fmt.Errorf("image %s: %w", p.Image, e)
			}
			m.Objects = append(m.Objects, o)
			seen[objKey(image, p.Image)] = true
		}
		if p.Applied != "" && !seen[objKey(profileBlob, p.Applied)] {
			b, e := profile.OpenBundle(s.Root, p.Applied)
			if e != nil {
				return e
			}
			data, e := io.ReadAll(io.LimitReader(b, limit(profileBlob)+1))
			ce := b.Close()
			if e != nil {
				return e
			}
			if ce != nil {
				return ce
			}
			o, e := writeObject(w, profileBlob, int64(len(data)), bytes.NewReader(data), p.Applied)
			if e != nil {
				return e
			}
			m.Objects = append(m.Objects, o)
			seen[objKey(profileBlob, p.Applied)] = true
		}
		disk := filepath.Join(temp, "cold.msb")
		if e = d.Snapshot(sources[i].VM, disk); e != nil {
			return e
		}
		if e = d.ValidateSnapshot(p.Image, disk, sources[i].DiskSizeGiB()); e != nil {
			return fmt.Errorf("checking native snapshot resources: %w", e)
		}
		o, e := fileObject(w, snapshot, disk, "")
		if e != nil {
			return e
		}
		if e = os.Remove(disk); e != nil {
			return e
		}
		p.Snapshot = o.Digest
		m.Objects = append(m.Objects, o)
	}
	if e = m.validate(m.Objects); e != nil {
		return e
	}
	b, e := json.Marshal(m)
	if e != nil {
		return e
	}
	if int64(len(b)) > limit(metadata) {
		return errors.New("manifest too large")
	}
	if e = w.flush(); e != nil {
		return e
	}
	if e = f.Sync(); e != nil {
		return e
	}
	// The destination-bound ownership record and authenticated terminator are
	// never written to the output (including temporary files) before retirement.
	if moving != nil {
		moving.Phase = "retired"
		moving.Destination = dest
		moving.Generation = m.Projects[0].Generation
		if e = s.Save(moving); e != nil {
			return e
		}
		if e = policy.Forget(s.Root, moving.VM); e != nil {
			return e
		}
	}
	if e = header(w, metadata, int64(len(b))); e != nil {
		return e
	}
	if _, e = w.Write(b); e != nil {
		return e
	}
	if e = w.finish(); e != nil {
		return e
	}
	if e = f.Sync(); e != nil {
		return e
	}
	if e = f.Close(); e != nil {
		return e
	}
	if e = os.Link(f.Name(), target); e != nil {
		return e
	}
	return core.SyncDir(dir)
}
