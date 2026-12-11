package workflow

import (
	"bufio"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"time"

	"bay.local/bay/internal/core"
	"bay.local/bay/internal/msb"
)

type handoff struct {
	ParentVM   string    `json:"parent_vm"`
	ParentHead string    `json:"parent_head"`
	SeedCommit string    `json:"seed_commit"`
	Tree       string    `json:"seed_tree"`
	Files      []string  `json:"included_wip,omitempty"`
	Expires    time.Time `json:"expires"`
	Stage      string    `json:"stage"` // creating, ready, returned, applying, applied, discarded
	Digest     string    `json:"patch_sha256,omitempty"`
}

func workerDir(s *core.Store, id string) string {
	return filepath.Join(s.Root, "workflows", "workers", id)
}
func (w *handoff) save(s *core.Store, id string) error {
	dir := workerDir(s, id)
	if e := privateDir(dir); e != nil {
		return e
	}
	b, e := json.Marshal(w)
	if e != nil {
		return e
	}
	return core.AtomicWrite(filepath.Join(dir, "handoff.json"), append(b, '\n'), 0600)
}
func loadWorker(s *core.Store, p *core.Project) (*handoff, error) {
	if p.Parent == "" {
		return nil, errors.New("not a disposable worker")
	}
	raw, e := os.ReadFile(filepath.Join(workerDir(s, p.ID), "handoff.json"))
	if e != nil {
		return nil, e
	}
	var w handoff
	if e = json.Unmarshal(raw, &w); e != nil {
		return nil, e
	}
	return &w, nil
}

// CheckWorker is the CLI's admission check before opening or executing in a worker. Call under its project lock.
func CheckWorker(s *core.Store, p *core.Project) error {
	if p.Parent == "" {
		return nil
	}
	w, e := loadWorker(s, p)
	if e != nil {
		return e
	}
	return w.usable(p)
}
func (w *handoff) usable(p *core.Project) error {
	if p.Network != "off" || p.Profile != "" || p.Applied != "" || w.Stage != "ready" || !oid(w.SeedCommit) || !oid(w.Tree) || p.Phase == "retired" || p.Phase == "retiring" {
		return errors.New("worker not available (incomplete, returned, retired, or unexpected authority)")
	}
	if !time.Now().Before(w.Expires) {
		return errors.New("worker expired; run bay worker gc")
	}
	return nil
}

type selections []string

func (s *selections) String() string { return strings.Join(*s, ",") }
func (s *selections) Set(v string) error {
	if len(v) > 4096 || len(*s) >= 128 || v == "" || v == "." || filepath.IsAbs(v) || filepath.Clean(v) != v || strings.HasPrefix(v, "-") || strings.IndexFunc(v, func(r rune) bool { return r < 32 || r == 127 }) >= 0 {
		return errors.New("include must be one clean relative literal file path")
	}
	for _, c := range strings.Split(v, "/") {
		if c == ".." || strings.EqualFold(c, ".git") {
			return errors.New("unsafe include path")
		}
	}
	for _, p := range *s {
		if p == v {
			return errors.New("duplicate include")
		}
	}
	*s = append(*s, v)
	return nil
}

func worker(s *core.Store, d *msb.Driver, args []string, out io.Writer) error {
	if len(args) == 0 {
		return errors.New("expected worker create|result|review|apply|discard|gc")
	}
	action := args[0]
	f := flags("worker " + action)
	if action == "gc" {
		if e := parse(f, args[1:]); e != nil {
			return e
		}
		return gc(s, d, out)
	}
	id := f.String("id", "", "worker ID")
	if action == "create" {
		parent := f.String("parent", "", "parent ID")
		ttl := f.Duration("ttl", 2*time.Hour, "worker lifetime")
		var include selections
		f.Var(&include, "include", "one literal WIP file")
		if e := parse(f, args[1:]); e != nil {
			return e
		}
		if !core.ValidID(*id) || !core.ValidID(*parent) {
			return errors.New("expected --parent PROJECT --id NEW_WORKER")
		}
		if *ttl <= 0 || *ttl > 7*24*time.Hour {
			return errors.New("ttl must be positive and at most 168h")
		}
		return locked(s, []string{*parent, *id}, func() error { return create(s, d, *parent, *id, *ttl, include, out) })
	}
	var digest string
	switch action {
	case "apply", "review":
		f.StringVar(&digest, "digest", "", "exact returned SHA-256")
	case "discard", "result":
	default:
		return errors.New("unknown worker action")
	}
	if e := parse(f, args[1:]); e != nil {
		return e
	}
	ids := []string{*id}
	if action == "apply" {
		p, e := s.Load(*id)
		if e != nil {
			return e
		}
		ids = append(ids, p.Parent)
	}
	return locked(s, ids, func() error {
		p, e := s.Load(*id)
		if e != nil {
			return e
		}
		w, e := loadWorker(s, p)
		if e != nil {
			return e
		}
		switch action {
		case "result":
			return result(s, d, p, w, out)
		case "discard":
			return discard(s, d, p, w)
		case "review", "apply":
			if !core.ValidDigest(digest) || w.Digest != digest {
				return errors.New("explicit --digest must match sealed result")
			}
			patch, e := openPatch(workerDir(s, p.ID), digest)
			if e != nil {
				return e
			}
			defer patch.Close()
			if action == "review" {
				return review(out, patch)
			}
			return apply(s, d, p, w, patch, out)
		}
		return errors.New("unknown worker action")
	})
}

func create(s *core.Store, d *msb.Driver, parent, id string, ttl time.Duration, files []string, out io.Writer) error {
	parentProject, e := s.Load(parent)
	if e != nil {
		return e
	}
	if parentProject.Parent != "" {
		return errors.New("nested workers are not supported")
	}
	if e = requireRunning(d, parentProject); e != nil {
		return e
	}
	if _, e = s.Load(id); e == nil {
		return errors.New("worker ID already registered")
	} else if !errors.Is(e, os.ErrNotExist) {
		return e
	}
	vm, e := core.NewVM()
	if e != nil {
		return e
	}
	state, e := d.State(vm)
	if e != nil {
		return e
	}
	if state != "missing" {
		return errors.New("VM name collision")
	}
	h, e := head(d, parentProject.VM)
	if e != nil {
		return e
	}
	tree, e := text(d, parentProject.VM, append([]string{"worker-tree"}, files...)...)
	if e != nil {
		return e
	}
	if !oid(tree) {
		return errors.New("guest returned invalid seed tree")
	}
	dir := workerDir(s, id)
	if e = privateDir(dir); e != nil {
		return e
	}
	seed, e := os.CreateTemp(dir, ".seed-")
	if e != nil {
		return e
	}
	defer seed.Close()
	if e = os.Remove(seed.Name()); e != nil {
		return e
	}
	if e = call(d, parentProject.VM, append([]string{"worker-seed"}, files...), nil, &bounded{seed, bundleLimit}); e != nil {
		return e
	}
	if _, e = seed.Seek(0, 0); e != nil {
		return e
	}
	// Construct from an allowlist, not a copy of the parent manifest or disk.
	p := &core.Project{Version: core.Schema, ID: id, VM: vm, Image: parentProject.Image, Network: "off", CPUs: parentProject.CPUs, Memory: parentProject.Memory, EntryKind: "shell", Entry: []string{"/bin/sh"}, Cwd: "/work/repo", Phase: "creating", Owner: s.Owner(), Generation: 1, Parent: parent}
	p.DiskGiB = parentProject.DiskSizeGiB()
	w := &handoff{ParentVM: parentProject.VM, ParentHead: h, Tree: tree, Files: files, Expires: time.Now().UTC().Add(ttl), Stage: "creating"}
	if e = w.save(s, id); e != nil {
		return e
	}
	if e = s.Save(p); e != nil {
		return e
	}
	provision := func() error {
		if e := d.LoadImage(p.Image); e != nil {
			return e
		}
		if e := d.Create(p, []string{"--no-net"}); e != nil {
			return e
		}
		if e := call(d, vm, []string{"init"}, seed, io.Discard); e != nil {
			return e
		}
		got, e := text(d, vm, "worker-tree")
		if e != nil {
			return e
		}
		if got != tree {
			return errors.New("parent changed while producing seed; worker not admitted")
		}
		w.SeedCommit, e = head(d, vm)
		if e != nil {
			return e
		}
		p.Revision = w.SeedCommit
		w.Stage = "ready"
		if e = w.save(s, id); e != nil {
			return e
		}
		p.Phase = "running"
		return s.Save(p)
	}
	if e = provision(); e != nil {
		return errors.Join(e, discard(s, d, p, w))
	}
	_, e = fmt.Fprintf(out, "worker=%s parent=%s seed=%s expires=%s network=off\n", id, parent, w.SeedCommit, w.Expires.Format(time.RFC3339Nano))
	return e
}

// Preserve the owned VM identity throughout teardown; gc can finish interrupted drops.
func retire(s *core.Store, d *msb.Driver, p *core.Project) error {
	if p.Phase == "retired" {
		return nil
	}
	p.Phase = "retiring"
	if e := s.Save(p); e != nil {
		return e
	}
	state, e := d.State(p.VM)
	if e != nil {
		return e
	}
	switch state {
	case "running":
		if e = d.Stop(p.VM); e != nil {
			return e
		}
		fallthrough
	case "stopped":
		if e = d.Remove(p.VM); e != nil {
			return e
		}
	case "missing":
	default:
		return errors.New("unknown owned VM state")
	}
	p.Phase = "retired"
	return s.Save(p)
}
func discard(s *core.Store, d *msb.Driver, p *core.Project, w *handoff) error {
	// Revoke admission before removing the bytes. A crash can leave a VM to reap,
	// never an available worker whose discard has already begun.
	w.Stage = "discarding"
	w.Digest = ""
	if e := w.save(s, p.ID); e != nil {
		return e
	}
	dir := workerDir(s, p.ID)
	entries, e := os.ReadDir(dir)
	if e != nil {
		return e
	}
	for _, ent := range entries {
		name := ent.Name()
		if !(strings.HasSuffix(name, ".patch") && core.ValidDigest(strings.TrimSuffix(name, ".patch")) || strings.HasPrefix(name, ".stream-") || strings.HasPrefix(name, ".seed-")) {
			continue
		}
		if e = os.Remove(filepath.Join(dir, name)); e != nil {
			return e
		}
	}
	if e = core.SyncDir(dir); e != nil {
		return e
	}
	if e = retire(s, d, p); e != nil {
		return e
	}
	w.Stage = "discarded"
	return w.save(s, p.ID)
}
func result(s *core.Store, d *msb.Driver, p *core.Project, w *handoff, out io.Writer) error {
	if w.Stage != "returned" {
		if e := w.usable(p); e != nil {
			return e
		}
		if e := requireRunning(d, p); e != nil {
			return e
		}
		sum, _, e := capture(workerDir(s, p.ID), ".patch", patchLimit, func(out io.Writer) error {
			return call(d, p.VM, []string{"worker-patch", w.SeedCommit}, nil, out)
		})
		if e != nil {
			return e
		}
		w.Stage = "returned"
		w.Digest = sum
		if e = w.save(s, p.ID); e != nil {
			return e
		}
	}
	_, reportErr := fmt.Fprintf(out, "worker=%s parent=%s patch_sha256=%s (not applied)\n", p.ID, p.Parent, w.Digest)
	return errors.Join(reportErr, retire(s, d, p))
}

// Escape terminal control bytes, C1 and invalid UTF-8 without splitting or omitting a diff hunk.
func review(out io.Writer, in io.Reader) error {
	w := bufio.NewWriter(out)
	r := bufio.NewReader(in)
	for {
		b, e := r.ReadByte()
		if errors.Is(e, io.EOF) {
			return w.Flush()
		}
		if e != nil {
			return e
		}
		switch {
		case b == '\n' || b == '\t' || b >= ' ' && b <= '~' && b != '\\':
			e = w.WriteByte(b)
		case b == '\\':
			_, e = w.WriteString(`\\`)
		default:
			_, e = fmt.Fprintf(w, `\x%02x`, b)
		}
		if e != nil {
			return e
		}
	}
}
func apply(s *core.Store, d *msb.Driver, p *core.Project, w *handoff, patch *os.File, out io.Writer) error {
	if w.Stage != "returned" {
		return fmt.Errorf("refusing apply/replay in result stage %q", w.Stage)
	}
	parent, e := s.Load(p.Parent)
	if e != nil {
		return e
	}
	if parent.VM != w.ParentVM || parent.Parent != "" {
		return errors.New("parent instance changed since fork")
	}
	if e = requireRunning(d, parent); e != nil {
		return e
	}
	current, e := head(d, parent.VM)
	if e != nil {
		return e
	}
	tree, e := text(d, parent.VM, append([]string{"worker-tree"}, w.Files...)...)
	if e != nil {
		return e
	}
	if current != w.ParentHead || tree != w.Tree {
		return errors.New("stale worker base: parent HEAD or selected WIP changed; no patch applied")
	}
	w.Stage = "applying"
	if e = w.save(s, p.ID); e != nil {
		return e
	}
	argv := append([]string{"worker-apply", w.Tree, "--"}, w.Files...)
	if e = call(d, parent.VM, argv, patch, io.Discard); e != nil {
		return fmt.Errorf("apply not confirmed (conflict or transport failure); inspect parent. No automatic retry: %w", e)
	}
	w.Stage = "applied"
	if e = w.save(s, p.ID); e != nil {
		return e
	}
	_, e = fmt.Fprintf(out, "applied %s to %s (working tree, not committed)\n", w.Digest, p.Parent)
	return e
}
func gc(s *core.Store, d *msb.Driver, out io.Writer) error {
	ps, e := s.List()
	if e != nil {
		return e
	}
	var errs []error
	for _, entry := range ps {
		if entry.Parent == "" || entry.Phase == "retired" {
			continue
		}
		e = locked(s, []string{entry.ID}, func() error {
			p, e := s.Load(entry.ID)
			if e != nil {
				return e
			}
			if p.Parent == "" || p.Phase == "retired" {
				return nil
			}
			w, e := loadWorker(s, p)
			if e != nil {
				return e
			}
			if w.Stage == "ready" && time.Now().Before(w.Expires) && p.Phase != "retiring" && p.Phase != "creating" {
				return nil
			}
			switch w.Stage {
			case "returned", "applying", "applied":
				e = retire(s, d, p)
			default:
				e = discard(s, d, p, w)
			}
			if e != nil {
				return e
			}
			_, e = fmt.Fprintf(out, "retired worker %s\n", p.ID)
			return e
		})
		if e != nil {
			errs = append(errs, fmt.Errorf("worker %s: %w", entry.ID, e))
		}
	}
	return errors.Join(errs...)
}
