package core

import (
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"syscall"
)

const Schema = 1

// Store is administrative state. It is not a security boundary from other processes of the same UID.
type Store struct {
	Root  string
	owner string
}

func ValidID(id string) bool {
	if len(id) < 1 || len(id) > 64 || id[0] < 'a' || id[0] > 'z' {
		return false
	}
	for _, c := range id {
		if !(c >= 'a' && c <= 'z' || c >= '0' && c <= '9' || c == '-' || c == '_') {
			return false
		}
	}
	return true
}
func ValidDigest(s string) bool {
	if len(s) != 64 {
		return false
	}
	for _, c := range s {
		if !(c >= 'a' && c <= 'f' || c >= '0' && c <= '9') {
			return false
		}
	}
	return true
}
func random(n int) (string, error) {
	b := make([]byte, n)
	if _, err := rand.Read(b); err != nil {
		return "", err
	}
	return hex.EncodeToString(b), nil
}
func NewVM() (string, error)   { s, err := random(10); return "bay-" + s, err }
func (s *Store) Owner() string { return s.owner }

func DefaultRoot() (string, error) {
	if s := os.Getenv("BAY_HOME"); s != "" {
		return s, nil
	}
	if s := os.Getenv("XDG_STATE_HOME"); s != "" {
		if !filepath.IsAbs(s) {
			return "", errors.New("XDG_STATE_HOME must be absolute")
		}
		return filepath.Join(s, "bay"), nil
	}
	h, e := os.UserHomeDir()
	if e != nil {
		return "", e
	}
	return filepath.Join(h, ".local", "state", "bay"), nil
}

func ownedDir(path string) error {
	info, e := os.Lstat(path)
	if e != nil {
		return e
	}
	st, ok := info.Sys().(*syscall.Stat_t)
	if !info.IsDir() || !ok || st.Uid != uint32(os.Getuid()) || info.Mode().Perm()&0077 != 0 {
		return fmt.Errorf("%s must be a private directory (0700) owned by this operator", path)
	}
	return nil
}
func Open(root string) (*Store, error) {
	if !filepath.IsAbs(root) || filepath.Clean(root) == "/" {
		return nil, errors.New("BAY_HOME must name an absolute, dedicated private directory")
	}
	root = filepath.Clean(root)
	if e := os.MkdirAll(root, 0700); e != nil {
		return nil, e
	}
	if e := ownedDir(root); e != nil {
		return nil, e
	}
	real, e := filepath.EvalSymlinks(root)
	if e != nil || real != root {
		return nil, fmt.Errorf("BAY_HOME must use its canonical path: %s", root)
	}
	// Lock the directory itself: pointing BAY_HOME at an unrelated nonempty
	// directory must not leave even a lockfile behind when initialization fails.
	dir, e := os.Open(root)
	if e != nil {
		return nil, e
	}
	defer dir.Close()
	for {
		e = syscall.Flock(int(dir.Fd()), syscall.LOCK_EX)
		if !errors.Is(e, syscall.EINTR) {
			break
		}
	}
	if e != nil {
		return nil, e
	}
	marker := filepath.Join(root, "owner")
	b, e := os.ReadFile(marker)
	if errors.Is(e, os.ErrNotExist) {
		entries, err := os.ReadDir(root)
		if err != nil {
			return nil, err
		}
		for _, ent := range entries {
			if ent.Name() != ".registry.lock" {
				return nil, errors.New("refusing to initialize a nonempty, unmarked BAY_HOME")
			}
		}
		id, err := random(16)
		if err != nil {
			return nil, err
		}
		b = []byte(id + "\n")
		if err = AtomicWrite(marker, b, 0600); err != nil {
			return nil, err
		}
	} else if e != nil {
		return nil, e
	}
	id := strings.TrimSpace(string(b))
	if len(id) != 32 {
		return nil, errors.New("invalid registry owner marker")
	}
	if _, e := hex.DecodeString(id); e != nil {
		return nil, errors.New("invalid registry owner marker")
	}
	for _, d := range []string{"projects", "locks", "images"} {
		p := filepath.Join(root, d)
		if err := os.MkdirAll(p, 0700); err != nil {
			return nil, err
		}
		if err := ownedDir(p); err != nil {
			return nil, err
		}
	}
	return &Store{Root: root, owner: id}, nil
}
func fileLock(path string, flags int) (func(), error) {
	fd, e := syscall.Open(path, syscall.O_RDWR|syscall.O_CREAT|syscall.O_CLOEXEC|syscall.O_NOFOLLOW, 0600)
	if e != nil {
		return nil, e
	}
	for {
		e = syscall.Flock(fd, syscall.LOCK_EX|flags)
		if !errors.Is(e, syscall.EINTR) {
			break
		}
	}
	if e != nil {
		syscall.Close(fd)
		return nil, e
	}
	return func() { syscall.Close(fd) }, nil
}
func (s *Store) Lock(id string) (func(), error) {
	return s.projectLock(id, 0)
}

// TryLock lets a dashboard skip a busy project instead of waiting for a
// lifecycle operation such as an image import to finish.
func (s *Store) TryLock(id string) (func(), error) {
	return s.projectLock(id, syscall.LOCK_NB)
}

func (s *Store) projectLock(id string, flags int) (func(), error) {
	if !ValidID(id) {
		return nil, fmt.Errorf("invalid project ID %q", id)
	}
	return fileLock(filepath.Join(s.Root, "locks", id+".lock"), flags)
}
func (s *Store) CatalogLock() (func(), error) {
	return fileLock(filepath.Join(s.Root, ".catalog.lock"), 0)
}
func SyncDir(path string) error {
	d, e := os.Open(path)
	if e != nil {
		return e
	}
	defer d.Close()
	return d.Sync()
}
func AtomicWrite(path string, data []byte, mode os.FileMode) error {
	dir := filepath.Dir(path)
	f, e := os.CreateTemp(dir, ".pending-*")
	if e != nil {
		return e
	}
	tmp := f.Name()
	defer os.Remove(tmp)
	defer f.Close()
	if e = f.Chmod(mode); e != nil {
		return e
	}
	if _, e = f.Write(data); e != nil {
		return e
	}
	if e = f.Sync(); e != nil {
		return e
	}
	if e = f.Close(); e != nil {
		return e
	}
	if e = os.Rename(tmp, path); e != nil {
		return e
	}
	return SyncDir(dir)
}
func (s *Store) path(id string) string { return filepath.Join(s.Root, "projects", id+".json") }
func Validate(p *Project) error {
	if p.Version != Schema || !ValidID(p.ID) || !ValidID(p.VM) || !strings.HasPrefix(p.VM, "bay-") || !ValidDigest(p.Image) || p.Owner == "" || p.Generation == 0 {
		return errors.New("invalid project identity, schema, image digest or generation")
	}
	if p.Network != "off" && p.Network != "open" && p.Network != "balanced" {
		return errors.New("unknown network mode")
	}
	if p.Memory < 128 || p.Memory > 16384 || p.CPUs < 1 || p.CPUs > 16 || !ValidDiskGiB(p.DiskSizeGiB()) {
		return errors.New("invalid VM resource limits")
	}
	switch p.Phase {
	case "creating", "stopped", "running", "maintenance", "retired", "importing", "failed", "stopping", "starting", "retiring":
	default:
		return fmt.Errorf("invalid phase %q", p.Phase)
	}
	if p.Binding != "" && !filepath.IsAbs(p.Binding) {
		return errors.New("binding must be absolute")
	}
	if p.Profile != "" && !ValidDigest(p.Profile) && !(strings.HasPrefix(p.Profile, "@") && ValidID(p.Profile[1:])) {
		return errors.New("invalid profile reference")
	}
	if p.Applied != "" && !ValidDigest(p.Applied) {
		return errors.New("invalid applied profile digest")
	}
	if p.Parent != "" && !ValidID(p.Parent) {
		return errors.New("invalid worker parent")
	}
	for _, a := range p.Entry {
		if strings.IndexByte(a, 0) >= 0 {
			return errors.New("invalid entry argv")
		}
	}
	return nil
}
func (s *Store) Save(p *Project) error {
	if e := Validate(p); e != nil {
		return e
	}
	if p.Owner != s.owner {
		return errors.New("foreign owner; refusing writable registration")
	}
	b, e := json.MarshalIndent(p, "", "  ")
	if e != nil {
		return e
	}
	return AtomicWrite(s.path(p.ID), append(b, '\n'), 0600)
}
func (s *Store) Load(id string) (*Project, error) {
	if !ValidID(id) {
		return nil, fmt.Errorf("invalid project ID %q", id)
	}
	f, e := os.Open(s.path(id))
	if e != nil {
		return nil, e
	}
	defer f.Close()
	var p Project
	dec := json.NewDecoder(io.LimitReader(f, 1<<20))
	if e = dec.Decode(&p); e != nil {
		return nil, e
	}
	if e = Validate(&p); e != nil {
		return nil, e
	}
	if p.ID != id || p.Owner != s.owner {
		return nil, errors.New("registry record identity mismatch")
	}
	return &p, nil
}
func (s *Store) List() ([]Project, error) {
	ents, e := os.ReadDir(filepath.Join(s.Root, "projects"))
	if e != nil {
		return nil, e
	}
	out := make([]Project, 0, len(ents))
	for _, ent := range ents {
		if !strings.HasSuffix(ent.Name(), ".json") {
			continue
		}
		p, e := s.Load(strings.TrimSuffix(ent.Name(), ".json"))
		if e != nil {
			return nil, e
		}
		out = append(out, *p)
	}
	sort.Slice(out, func(i, j int) bool { return out[i].ID < out[j].ID })
	return out, nil
}
func CanonicalDir(path string) (string, error) {
	p, e := filepath.Abs(path)
	if e != nil {
		return "", e
	}
	p, e = filepath.EvalSymlinks(p)
	if e != nil {
		return "", e
	}
	st, e := os.Stat(p)
	if e != nil {
		return "", e
	}
	if !st.IsDir() {
		return "", errors.New("binding must be a directory")
	}
	return p, nil
}
func (s *Store) Resolve(start string) (string, error) {
	c, e := CanonicalDir(start)
	if e != nil {
		return "", e
	}
	all, e := s.List()
	if e != nil {
		return "", e
	}
	for {
		for _, p := range all {
			if p.Binding == c && p.Phase != "retired" {
				return p.ID, nil
			}
		}
		up := filepath.Dir(c)
		if up == c {
			break
		}
		c = up
	}
	return "", errors.New("no enrolled Bay binding at this folder or its parents; use bay open --id ID")
}
