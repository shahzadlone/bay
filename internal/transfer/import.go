package transfer

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"slices"

	"bay.local/bay/internal/core"
	"bay.local/bay/internal/profile"
)

// A receipt binds recovery to exactly this verified manifest, target and VM.
// It is not a distributed lease. Registry owner markers and receipts must not
// be cloned or rolled back. Only the owning operator has access to them.
type receipt struct {
	Manifest string `json:"manifest"`
	SourceID string `json:"source_id"`
	VM       string `json:"vm"`
	Ready    bool   `json:"ready"`
}
type restorePlan struct {
	source         portable
	project        *core.Project
	journal        string
	claim          receipt
	existing, done bool
}

func readReceipt(path string) (receipt, error) {
	f, st, e := regular(path)
	if e != nil {
		return receipt{}, e
	}
	defer f.Close()
	if st.Size() > 1024 {
		return receipt{}, errors.New("invalid import receipt")
	}
	b, e := io.ReadAll(io.LimitReader(f, 1025))
	if e != nil {
		return receipt{}, e
	}
	var r receipt
	if e = json.Unmarshal(b, &r); e != nil {
		return r, e
	}
	if !core.ValidDigest(r.Manifest) || !core.ValidID(r.VM) {
		return r, errors.New("invalid import receipt identity")
	}
	return r, nil
}
func (p *restorePlan) saveClaim() error {
	b, e := json.Marshal(p.claim)
	if e != nil {
		return e
	}
	return core.AtomicWrite(p.journal, b, 0600)
}
func (a *staged) targetIDs(owner, fork, prefix string) ([]string, error) {
	if a.Destination != "" {
		if a.Destination != owner || fork != "" || prefix != "" {
			return nil, errors.New("move is bound to its destination owner and original ID")
		}
		return []string{a.Projects[0].ID}, nil
	}
	if (fork == "") == (prefix == "") || fork != "" && len(a.Projects) != 1 {
		return nil, errors.New("backups require --fork NEW_ID (one project) or --fork-prefix PREFIX")
	}
	sourceIDs := make(map[string]bool)
	for _, p := range a.Projects {
		sourceIDs[p.ID] = true
	}
	var ids []string
	for _, p := range a.Projects {
		id := fork
		if prefix != "" {
			id = prefix + p.ID
		}
		if !core.ValidID(id) || sourceIDs[id] {
			return nil, fmt.Errorf("fork requires a new valid ID, got %q", id)
		}
		ids = append(ids, id)
	}
	return ids, nil
}
func (a *staged) plan(s *core.Store, d backend, ids []string, dir string) ([]restorePlan, error) {
	plans := make([]restorePlan, len(ids))
	unfinished := false
	for i, id := range ids {
		src := a.Projects[i]
		gen := uint64(1)
		if a.Destination != "" {
			gen = src.Generation
		}
		journal := filepath.Join(dir, id+".json")
		claim, err := readReceipt(journal)
		has := err == nil
		if err != nil && !errors.Is(err, os.ErrNotExist) {
			return nil, err
		}
		prior, err := s.Load(id)
		exists := err == nil
		if err != nil && !errors.Is(err, os.ErrNotExist) {
			return nil, err
		}
		if has && (claim.Manifest != a.signature || claim.SourceID != src.ID) || exists && (!has || prior.VM != claim.VM || prior.Generation != gen) {
			return nil, fmt.Errorf("project %s collides with a prior registration", id)
		}
		if !has {
			vm, e := core.NewVM()
			if e != nil {
				return nil, e
			}
			state, e := d.State(vm)
			if e != nil {
				return nil, e
			}
			if state != "missing" {
				return nil, errors.New("new runtime name collision")
			}
			claim = receipt{Manifest: a.signature, VM: vm, SourceID: src.ID}
		}
		p := src.project(id, claim.VM, s.Owner(), gen)
		if err = core.Validate(p); err != nil {
			return nil, err
		}
		pl := restorePlan{source: src, project: p, journal: journal, claim: claim, existing: exists}
		if claim.Ready && !exists {
			return nil, fmt.Errorf("project %s handoff already consumed", id)
		}
		if exists && prior.Phase != "importing" {
			if !claim.Ready || !slices.Contains([]string{"running", "stopped"}, prior.Phase) {
				return nil, fmt.Errorf("project %s cannot resume import in phase %s", id, prior.Phase)
			}
			pl.project = prior
			pl.done = true
		}
		if !pl.done {
			unfinished = true
		}
		plans[i] = pl
	}
	if !unfinished {
		return nil, errors.New("archive already imported; refusing registration collision")
	}
	// Do not start another member (or install objects) until all verified
	// disks agree with the registry. A completed member may since have opened.
	for _, pl := range plans {
		if !pl.claim.Ready {
			continue
		}
		want := "stopped"
		if pl.done {
			want = pl.project.Phase
		}
		state, err := d.State(pl.project.VM)
		if err != nil {
			return nil, fmt.Errorf("checking verified import %s: %w", pl.project.ID, err)
		}
		if state != want {
			return nil, fmt.Errorf("verified import %s: expected native state %s, got %s; refusing to resume", pl.project.ID, want, state)
		}
	}
	return plans, nil
}
func verifyImage(path, digest string) error {
	f, st, e := regular(path)
	if e != nil {
		return e
	}
	defer f.Close()
	if st.Size() < 1 || st.Size() > limit(image) {
		return errors.New("invalid existing image size")
	}
	h := sha256.New()
	if _, e = io.Copy(h, f); e != nil {
		return e
	}
	if hex.EncodeToString(h.Sum(nil)) != digest {
		return errors.New("existing image conflicts with required digest")
	}
	return nil
}
func (a *staged) install(s *core.Store, d backend) error {
	for _, o := range a.Objects {
		k := o.Kind[0]
		source := a.files[o.Kind+o.Digest]
		switch k {
		case image:
			dest := filepath.Join(s.Root, "images", o.Digest+".tar")
			e := os.Link(source, dest)
			if errors.Is(e, os.ErrExist) {
				e = verifyImage(dest, o.Digest)
			}
			if e != nil {
				return e
			}
			if e = core.SyncDir(filepath.Dir(dest)); e != nil {
				return e
			}
			if e = d.LoadImage(o.Digest); e != nil {
				return e
			}
		case profileBlob:
			f, e := os.Open(source)
			if e != nil {
				return e
			}
			e = profile.Install(s.Root, o.Digest, f)
			ce := f.Close()
			if e != nil {
				return e
			}
			if ce != nil {
				return ce
			}
		}
	}
	return nil
}
func finishProject(s *core.Store, d backend, p *restorePlan, snap string) error {
	if p.done {
		return nil
	}
	if !p.existing {
		if e := p.saveClaim(); e != nil {
			return e
		}
		if e := s.Save(p.project); e != nil {
			return e
		}
	}
	vm := p.project.VM
	state, e := d.State(vm)
	if e != nil {
		return e
	}
	if !p.claim.Ready {
		// An interrupted native create can leave an offline boot in progress or a
		// stopped but incomplete disk. Only remove the random, reserved VM; never
		// adopt it as verified or try to repair a different existing VM.
		if !p.existing && state != "missing" {
			return errors.New("runtime name collision after reservation; refusing to remove unrelated VM")
		}
		if state == "running" {
			if e = d.Stop(vm); e != nil {
				return e
			}
			state = "stopped"
		}
		if state == "stopped" {
			if e = d.Remove(vm); e != nil {
				return e
			}
		} else if state != "missing" {
			return errors.New("unrecognized interrupted runtime state")
		}
		if e = d.Restore(p.project, snap, []string{"--no-net"}); e != nil {
			return e
		}
		state, e = d.State(vm)
		if e != nil {
			return e
		}
		if state != "stopped" {
			return errors.New("restore did not leave a stopped disk")
		}
		p.claim.Ready = true
		if e = p.saveClaim(); e != nil {
			return e
		}
	} else if state != "stopped" {
		return errors.New("verified import disk missing or unexpectedly running; refusing to commit")
	}
	p.project.Phase = "stopped"
	return s.Save(p.project)
}
func importFrom(s *core.Store, d backend, key []byte, archive, fork, prefix string, out io.Writer) error {
	stage, e := os.MkdirTemp(s.Root, ".verify-transfer-")
	if e != nil {
		return e
	}
	defer os.RemoveAll(stage)
	a, e := readArchiveFile(archive, key, stage)
	if e != nil {
		return e
	}
	ids, e := a.targetIDs(s.Owner(), fork, prefix)
	if e != nil {
		return e
	}
	catalog, e := s.CatalogLock()
	if e != nil {
		return e
	}
	unlock, e := lockIDs(s, ids)
	catalog()
	if e != nil {
		return e
	}
	defer unlock()
	dir := filepath.Join(s.Root, "transfer-receipts")
	if e = os.MkdirAll(dir, 0700); e != nil {
		return e
	}
	if e = core.SyncDir(s.Root); e != nil {
		return e
	}
	plans, e := a.plan(s, d, ids, dir)
	if e != nil {
		return e
	}
	if e = a.install(s, d); e != nil {
		return e
	}
	for i := range plans {
		p := &plans[i]
		if !p.done && !p.claim.Ready {
			if e = d.ValidateSnapshot(p.source.Image, a.files[objKey(snapshot, p.source.Snapshot)], p.project.DiskSizeGiB()); e != nil {
				return fmt.Errorf("checking native snapshot resources: %w", e)
			}
		}
	}
	for i := range plans {
		p := &plans[i]
		if e = finishProject(s, d, p, a.files[objKey(snapshot, p.source.Snapshot)]); e != nil {
			return fmt.Errorf("import %s: %w", p.project.ID, e)
		}
		if !p.done {
			if _, e = fmt.Fprintf(out, "%s: imported stopped, network off\n", p.project.ID); e != nil {
				return e
			}
			if p.source.Wanted != "" && p.source.Wanted != p.source.Applied {
				if _, e = fmt.Fprintf(out, "%s: previous profile selection %s not activated\n", p.project.ID, p.source.Wanted); e != nil {
					return e
				}
			}
		}
	}
	return nil
}
