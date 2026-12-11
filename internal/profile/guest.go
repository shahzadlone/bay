package profile

import (
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"syscall"
)

const stateDir = ".bay-profile"

// Generations contain an authenticated manifest plus separate read-only
// payloads. No caller-controlled pathname is unpacked as a generation member.
func payloadName(target string) string { return "file-" + digest([]byte(target)) }
func managedLink(target string) string {
	return strings.Repeat("../", strings.Count(target, "/")) + stateDir + "/current/" + payloadName(target)
}

func stage(state *os.File, id string, data []byte, b *bundle) error {
	gens, err := dirAt(state, "generations", true)
	if err != nil {
		return err
	}
	defer gens.Close()
	if gen, e := dirAt(gens, id, false); e == nil {
		gen.Close()
		return nil
	} else if !errors.Is(e, os.ErrNotExist) {
		return e
	}
	tmp, err := os.MkdirTemp(fdPath(gens), ".stage-")
	if err != nil {
		return err
	}
	defer os.RemoveAll(tmp)
	g, err := dirAt(gens, filepath.Base(tmp), false)
	if err != nil {
		return err
	}
	defer g.Close()
	if err := immutable(g, "bundle", data); err != nil {
		return err
	}
	for _, e := range b.Files {
		if e.Mode == "managed" {
			if err := immutable(g, payloadName(e.To), []byte(e.Text)); err != nil {
				return err
			}
		}
	}
	if err := os.Rename(tmp, at(gens, id)); err != nil {
		return err
	}
	return gens.Sync()
}

func generation(state *os.File, id string) (*bundle, error) {
	if id == "" {
		return nil, nil
	}
	if !digestRE.MatchString(id) {
		return nil, errors.New("invalid stored generation digest")
	}
	g, err := dirAt(state, "generations/"+id, false)
	if err != nil {
		return nil, err
	}
	defer g.Close()
	data, err := readFile(g, "bundle", maxBundle)
	if err != nil {
		return nil, err
	}
	b, err := parseBundle(data, id)
	if err != nil {
		return nil, err
	}
	// Reject extraneous members too: a stale link awaiting cleanup must
	// never resolve through an undeclared payload in the next generation.
	members := 1
	for _, e := range b.Files {
		if e.Mode == "managed" {
			members++
		}
	}
	names, err := g.Readdirnames(members + 1)
	if (err != nil && err != io.EOF) || len(names) != members {
		return nil, errors.New("unexpected generation members")
	}
	for _, e := range b.Files {
		if e.Mode != "managed" {
			continue
		}
		p, err := readFile(g, payloadName(e.To), maxText)
		if err != nil || string(p) != e.Text {
			return nil, fmt.Errorf("managed generation drift at %s; back up local edits and restore the verified bytes", e.To)
		}
	}
	return b, nil
}

func current(state *os.File) (string, error) {
	n := at(state, "current")
	info, err := os.Lstat(n)
	if errors.Is(err, os.ErrNotExist) {
		return "", nil
	}
	if err != nil {
		return "", err
	}
	if info.Mode()&os.ModeSymlink == 0 || info.Sys().(*syscall.Stat_t).Nlink != 1 {
		return "", errors.New("invalid current generation link")
	}
	s, err := os.Readlink(n)
	if err != nil {
		return "", err
	}
	id, ok := strings.CutPrefix(s, "generations/")
	if !ok || !digestRE.MatchString(id) {
		return "", errors.New("invalid current generation reference")
	}
	return id, nil
}

type transaction struct {
	home, state *os.File
	base, next  string
	old, new    map[string]entry
	targets     []string
}

func transition(h, s *os.File, base, next string) (*transaction, error) {
	a, err := generation(s, base)
	if err != nil {
		return nil, err
	}
	b := a
	if base != next {
		b, err = generation(s, next)
		if err != nil {
			return nil, err
		}
	}
	t := &transaction{home: h, state: s, base: base, next: next, old: byTarget(a), new: byTarget(b)}
	for k := range t.old {
		t.targets = append(t.targets, k)
	}
	for k := range t.new {
		if _, ok := t.old[k]; !ok {
			t.targets = append(t.targets, k)
		}
	}
	sort.Strings(t.targets)
	return t, nil
}

func (t *transaction) seen(k string) (bool, error) {
	b, err := readFile(t.state, "seeded/"+payloadName(k), 4)
	if errors.Is(err, os.ErrNotExist) {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	if string(b) != "seed" {
		return false, errors.New("invalid seed marker")
	}
	return true, nil
}

// Kinds distinguish an intact Bay link from an unrelated file that merely has
// matching contents. Never read/follow a private destination to decide ownership.
func targetKind(p *os.File, k string) (string, os.FileInfo, error) {
	n := at(p, filepath.Base(k))
	info, err := os.Lstat(n)
	if errors.Is(err, os.ErrNotExist) {
		return "missing", nil, nil
	}
	if err != nil {
		return "", nil, err
	}
	if info.Mode()&os.ModeSymlink != 0 && info.Sys().(*syscall.Stat_t).Nlink == 1 {
		dest, err := os.Readlink(n)
		if err != nil {
			return "", nil, err
		}
		if dest == managedLink(k) {
			return "link", info, nil
		}
	}
	if info.Mode().IsRegular() {
		if info.Sys().(*syscall.Stat_t).Nlink == 1 {
			return "file", info, nil
		}
		return "hardlink", info, nil
	}
	return "other", info, nil
}

func (t *transaction) kind(k string) (string, os.FileInfo, error) {
	p, err := dirAt(t.home, filepath.Dir(k), false)
	if errors.Is(err, os.ErrNotExist) {
		return "missing", nil, nil
	}
	if err != nil {
		return "", nil, err
	}
	defer p.Close()
	return targetKind(p, k)
}

func conflict(k string) error {
	return fmt.Errorf("profile conflict at %s: keep a private backup and restore the expected Bay link, or choose a different target; no private file will be overwritten", k)
}

func (t *transaction) check(replay, switched bool) error {
	for _, k := range t.targets {
		old, new := t.old[k].Mode, t.new[k].Mode
		if old != "managed" && new != "managed" && new != "seed" {
			continue
		}
		if new == "seed" && old != "managed" {
			seen, err := t.seen(k)
			if err != nil {
				return err
			}
			if seen {
				continue
			}
		}
		kind, info, err := t.kind(k)
		if err != nil {
			return fmt.Errorf("target %s: %w", k, err)
		}
		switch {
		case old == "managed":
			if kind == "link" {
				continue
			}
			if replay && switched && new != "managed" && kind == "missing" {
				continue
			}
			if !(replay && switched && new == "seed" && (kind == "file" || kind == "hardlink")) {
				return conflict(k)
			}
		case new == "managed":
			if kind != "missing" && !(replay && kind == "link") {
				return conflict(k)
			}
			continue
		}
		if new == "seed" {
			if kind == "hardlink" && replay && info.Sys().(*syscall.Stat_t).Nlink == 2 {
				stage, err := os.Lstat(at(t.state, "seed-"+payloadName(k)))
				if err == nil && os.SameFile(stage, info) {
					continue
				}
			}
			if kind != "missing" && kind != "file" {
				return conflict(k)
			}
		}
	}
	return nil
}

// Establish new links before switching current. For shared managed targets
// a single rename changes all content at once. Removed links are cleaned only
// after the swap; while interrupted they can dangle, never point at private data.
func (t *transaction) activate() error {
	for _, k := range t.targets {
		if t.new[k].Mode != "managed" || t.old[k].Mode == "managed" {
			continue
		}
		p, err := dirAt(t.home, filepath.Dir(k), true)
		if err != nil {
			return err
		}
		kind, _, err := targetKind(p, k)
		if err == nil && kind != "link" {
			if kind != "missing" {
				err = conflict(k)
			} else {
				err = os.Symlink(managedLink(k), at(p, filepath.Base(k)))
			}
		}
		if err == nil {
			err = p.Sync()
		}
		p.Close()
		if err != nil {
			return err
		}
	}
	n := at(t.state, "next")
	dest := "generations/" + t.next
	if err := os.Symlink(dest, n); err != nil {
		if !errors.Is(err, os.ErrExist) {
			return err
		}
		s, e := os.Readlink(n)
		if e != nil || s != dest {
			return errors.New("invalid pending generation link")
		}
	}
	if err := os.Rename(n, at(t.state, "current")); err != nil {
		return err
	}
	return t.state.Sync()
}

func (t *transaction) removeOld(k string) error {
	p, err := dirAt(t.home, filepath.Dir(k), false)
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		return err
	}
	defer p.Close()
	kind, _, err := targetKind(p, k)
	if err != nil {
		return err
	}
	if kind == "missing" {
		return nil
	}
	if kind != "link" {
		if t.new[k].Mode == "seed" && (kind == "file" || kind == "hardlink") {
			return nil
		}
		return conflict(k)
	}
	if err := os.Remove(at(p, filepath.Base(k))); err != nil {
		return err
	}
	return p.Sync()
}

// link(2) is atomic and never overwrites an existing destination. A journaled,
// fsynced staging inode lets us recover even between link and unlink. A private
// preexisting file is left completely alone; its contents aren't inspected.
func (t *transaction) seed(k string) error {
	seen, err := t.seen(k)
	if err != nil || seen {
		return err
	}
	p, err := dirAt(t.home, filepath.Dir(k), true)
	if err != nil {
		return err
	}
	defer p.Close()
	kind, info, err := targetKind(p, k)
	if err != nil {
		return err
	}
	leaf := "seed-" + payloadName(k)
	tmp := at(t.state, leaf)
	dest := at(p, filepath.Base(k))
	switch kind {
	case "missing":
		if err := replaceFile(t.state, leaf, []byte(t.new[k].Text), 0600); err != nil {
			return err
		}
		if err := os.Link(tmp, dest); err != nil {
			return err
		}
	case "hardlink":
		fi, err := os.Lstat(tmp)
		if err != nil || info.Sys().(*syscall.Stat_t).Nlink != 2 || !os.SameFile(info, fi) {
			return conflict(k)
		}
	case "file":
	default:
		return conflict(k)
	}
	if err := p.Sync(); err != nil {
		return err
	}
	if err := os.Remove(tmp); err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	if err := t.state.Sync(); err != nil {
		return err
	}
	marks, err := dirAt(t.state, "seeded", true)
	if err != nil {
		return err
	}
	defer marks.Close()
	return immutable(marks, payloadName(k), []byte("seed"))
}

func (t *transaction) finish() error {
	for _, k := range t.targets {
		if t.old[k].Mode == "managed" && t.new[k].Mode != "managed" {
			if err := t.removeOld(k); err != nil {
				return err
			}
		}
		if t.new[k].Mode == "seed" {
			if err := t.seed(k); err != nil {
				return err
			}
		}
	}
	if err := os.Remove(at(t.state, "pending")); err != nil {
		return err
	}
	return t.state.Sync()
}

func (t *transaction) begin() error {
	if err := t.check(false, false); err != nil {
		return err
	}
	return replaceFile(t.state, "pending", []byte(t.base+"\n"+t.next), 0600)
}

func recoverPending(h, s *os.File) error {
	pending, err := readFile(s, "pending", 129)
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		return err
	}
	a, b, ok := strings.Cut(string(pending), "\n")
	if !ok || !digestRE.MatchString(b) || a == b || (a != "" && !digestRE.MatchString(a)) {
		return errors.New("corrupt profile activation journal")
	}
	cur, err := current(s)
	if err != nil {
		return err
	}
	if cur != a && cur != b {
		return errors.New("journal does not match current generation")
	}
	t, err := transition(h, s, a, b)
	if err != nil {
		return err
	}
	if err = t.check(true, cur == b); err != nil {
		return err
	}
	if cur != b {
		if err = t.activate(); err != nil {
			return err
		}
	}
	return t.finish()
}

// ApplyGuest validates and applies the stream as the guest user. The caller
// must quiesce guest writers (not just serialize Bay requests) before invoking.
// Interrupted installations roll forward on retry before processing a new request.
func ApplyGuest(src io.Reader, home string) error {
	return applyGuest(src, home, "")
}

// ApplyGuestDigest additionally binds activation to the controller's expected
// digest, passed independently of the stream.
func ApplyGuestDigest(src io.Reader, home, want string) error {
	if !digestRE.MatchString(want) {
		return errors.New("invalid profile digest")
	}
	return applyGuest(src, home, want)
}

func applyGuest(src io.Reader, home, want string) error {
	data, err := bounded(src, maxBundle)
	if err != nil {
		return err
	}
	id := digest(data)
	if want != "" && id != want {
		return errors.New("incoming profile digest mismatch")
	}
	b, err := parseBundle(data, "")
	if err != nil {
		return err
	}
	h, err := absDir(home)
	if err != nil {
		return err
	}
	defer h.Close()
	s, err := lockedDir(h, stateDir)
	if err != nil {
		return err
	}
	defer s.Close()
	if err := recoverPending(h, s); err != nil {
		return err
	}
	cur, err := current(s)
	if err != nil {
		return err
	}
	if cur != id {
		if err := stage(s, id, data, b); err != nil {
			return err
		}
	}
	t, err := transition(h, s, cur, id)
	if err != nil {
		return err
	}
	if cur == id {
		return t.check(false, false)
	}
	if err := t.begin(); err != nil {
		return err
	}
	if err := t.activate(); err != nil {
		return err
	}
	return t.finish()
}
