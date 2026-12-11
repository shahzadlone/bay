// Package sessionmap owns a portable tree, separate from the machine's launch authorizations.
package sessionmap

import (
	"bytes"
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"syscall"
	"unicode"
	"unicode/utf8"
)

type entry struct {
	ID     string `json:"id"`
	Parent string `json:"parent,omitempty"`
	Name   string `json:"name"`
	Kind   string `json:"kind"`
	Bay    string `json:"bay_id,omitempty"`
	Repo   string `json:"repo,omitempty"`
	Digest string `json:"recipe_sha256,omitempty"`
}
type tree struct {
	Version int     `json:"version"`
	Entries []entry `json:"entries"`
}
type binding struct {
	Dir    string          `json:"cwd,omitempty"`
	Argv   []string        `json:"argv,omitempty"`
	Recipe *recipeApproval `json:"recipe,omitempty"`
}

func (b binding) local() bool { return b.Recipe == nil && len(b.Argv) != 0 }

type store struct{ path, private string }

var opaque = regexp.MustCompile(`^[a-f0-9]{32}$`)
var slug = regexp.MustCompile(`^[a-z][a-z0-9_-]{0,63}$`)

const maxBytes = 4 << 20

func newID() (string, error) {
	var raw [16]byte
	_, err := rand.Read(raw[:])
	return hex.EncodeToString(raw[:]), err
}
func cleanName(s string) bool {
	return len(s) <= 256 && strings.TrimSpace(s) != "" && utf8.ValidString(s) && strings.IndexFunc(s, func(r rune) bool { return !unicode.IsPrint(r) }) < 0
}
func (t *tree) index(id string) int {
	for i := range t.Entries {
		if t.Entries[i].ID == id {
			return i
		}
	}
	return -1
}
func (t *tree) validate() error {
	if t.Version != 1 || t.Entries == nil || len(t.Entries) > 10000 {
		return errors.New("expected a version 1 map with an entries array (maximum 10000 entries)")
	}
	byID := make(map[string]entry, len(t.Entries))
	bays := map[string]bool{}
	for _, e := range t.Entries {
		if !opaque.MatchString(e.ID) || !cleanName(e.Name) {
			return fmt.Errorf("invalid entry ID or name: %q", e.ID)
		}
		if _, ok := byID[e.ID]; ok {
			return fmt.Errorf("duplicate entry %q", e.ID)
		}
		byID[e.ID] = e
		switch e.Kind {
		case "group", "local":
			if e.Bay != "" || e.Repo != "" || e.Digest != "" {
				return errors.New("bay_id, repo and recipe_sha256 belong only on Bay entries")
			}
		case "bay":
			if !slug.MatchString(e.Bay) || bays[e.Bay] {
				return fmt.Errorf("invalid or duplicate Bay ID %q", e.Bay)
			}
			if (e.Repo != "" || e.Digest != "") && (!publicRepo(e.Repo) || !digestPattern.MatchString(e.Digest)) {
				return errors.New("portable recipe requires both a public HTTPS repo URL and a lowercase SHA-256")
			}
			bays[e.Bay] = true
		default:
			return fmt.Errorf("unknown kind %q", e.Kind)
		}
	}
	for _, e := range t.Entries {
		for depth := 0; e.Parent != ""; depth++ {
			p, ok := byID[e.Parent]
			if !ok || p.Kind != "group" {
				return fmt.Errorf("missing group parent for %q", e.Name)
			}
			if depth >= 64 {
				return errors.New("map contains a cycle or exceeds 64 nested groups")
			}
			e = p
		}
	}
	return nil
}
func locations(path string) (store, error) {
	cfg, err := os.UserConfigDir()
	if err != nil && path == "" {
		return store{}, err
	}
	if path == "" {
		if !filepath.IsAbs(cfg) {
			return store{}, errors.New("config home must be absolute")
		}
		path = filepath.Join(cfg, "session-map", "map.json")
	}
	path, err = filepath.Abs(path)
	if err != nil {
		return store{}, err
	}
	base := os.Getenv("XDG_STATE_HOME")
	if base == "" {
		home, e := os.UserHomeDir()
		if e != nil {
			return store{}, e
		}
		base = filepath.Join(home, ".local", "state")
	}
	if !filepath.IsAbs(base) {
		return store{}, errors.New("state home must be absolute")
	}
	private := filepath.Join(base, "session-map")
	if path == private || strings.HasPrefix(path, private+"/") {
		return store{}, errors.New("portable map cannot live in the bindings directory")
	}
	return store{path, private}, nil
}
func (s store) bindingsPath() string {
	sum := sha256.Sum256([]byte(s.path))
	return filepath.Join(s.private, hex.EncodeToString(sum[:])+".json")
}
func privateInfo(st os.FileInfo) bool {
	v, ok := st.Sys().(*syscall.Stat_t)
	return ok && v.Uid == uint32(os.Geteuid()) && st.Mode().Perm()&0077 == 0
}
func (s store) checkPrivate(create bool) error {
	if create {
		if err := os.MkdirAll(s.private, 0700); err != nil {
			return err
		}
	}
	st, err := os.Lstat(s.private)
	if err != nil {
		return err
	}
	if !st.IsDir() || !privateInfo(st) {
		return errors.New("bindings require a private, user-owned state directory")
	}
	return nil
}
func readJSON(path string, dst any, private bool) error {
	f, err := os.OpenFile(path, os.O_RDONLY|syscall.O_NOFOLLOW|syscall.O_NONBLOCK, 0)
	if err != nil {
		return err
	}
	defer f.Close()
	st, err := f.Stat()
	if err != nil {
		return err
	}
	if !st.Mode().IsRegular() || st.Size() > maxBytes || (private && !privateInfo(st)) {
		return fmt.Errorf("refusing non-regular, oversized or non-private file %q", path)
	}
	b, err := io.ReadAll(io.LimitReader(f, maxBytes+1))
	if err != nil {
		return err
	}
	if len(b) > maxBytes || !utf8.Valid(b) {
		return errors.New("invalid or oversized JSON")
	}
	dec := json.NewDecoder(bytes.NewReader(b))
	dec.DisallowUnknownFields()
	if err := dec.Decode(dst); err != nil {
		return err
	}
	var extra any
	if err := dec.Decode(&extra); err != io.EOF {
		return errors.New("trailing JSON data")
	}
	return nil
}
func (s store) load() (tree, error) {
	var t tree
	err := readJSON(s.path, &t, false)
	if err == nil {
		err = t.validate()
	}
	return t, err
}
func (s store) bindings() (map[string]binding, error) {
	b := map[string]binding{}
	err := s.checkPrivate(false)
	if err == nil {
		err = readJSON(s.bindingsPath(), &b, true)
	}
	if errors.Is(err, os.ErrNotExist) {
		return b, nil
	}
	if err == nil && b == nil {
		err = errors.New("invalid bindings object")
	}
	if err == nil {
		for id, v := range b {
			if !opaque.MatchString(id) {
				return nil, errors.New("invalid binding ID")
			}
			if a := v.Recipe; a != nil {
				if v.Dir != "" || len(v.Argv) != 0 || !filepath.IsAbs(a.Path) || !publicRepo(a.Repo) || !slug.MatchString(a.Bay) || !digestPattern.MatchString(a.Digest) {
					return nil, errors.New("invalid recipe approval")
				}
			} else if !filepath.IsAbs(v.Dir) || len(v.Argv) == 0 || !filepath.IsAbs(v.Argv[0]) {
				return nil, errors.New("invalid binding")
			}
		}
	}
	return b, err
}

// Each edit is a short transaction serialized on the map's parent directory;
// the directory inode survives atomic replacement of either JSON document.
func (s store) locked(fn func() error) error {
	dir, err := os.Open(filepath.Dir(s.path))
	if err != nil {
		return err
	}
	defer dir.Close()
	if err = syscall.Flock(int(dir.Fd()), syscall.LOCK_EX); err != nil {
		return err
	}
	return fn()
}
func save(path string, data any) error {
	b, err := json.MarshalIndent(data, "", "  ")
	if err != nil {
		return err
	}
	if len(b)+1 > maxBytes {
		return errors.New("file size limit exceeded")
	}
	d := filepath.Dir(path)
	f, err := os.CreateTemp(d, ".map-*")
	if err != nil {
		return err
	}
	defer os.Remove(f.Name())
	if _, err = f.Write(append(b, '\n')); err == nil {
		err = f.Sync()
	}
	if closeErr := f.Close(); err == nil {
		err = closeErr
	}
	if err != nil {
		return err
	}
	if err = os.Rename(f.Name(), path); err != nil {
		return err
	}
	df, err := os.Open(d)
	if err != nil {
		return err
	}
	defer df.Close()
	return df.Sync()
}
func (s store) saveBindings(b map[string]binding) error {
	if err := s.checkPrivate(true); err != nil {
		return err
	}
	return save(s.bindingsPath(), b)
}
