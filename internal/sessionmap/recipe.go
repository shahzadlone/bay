package sessionmap

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"syscall"
)

var digestPattern = regexp.MustCompile(`^[0-9a-f]{64}$`)
var dnsLabel = regexp.MustCompile(`^[a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?$`)

type recipeApproval struct {
	Path   string `json:"path"`
	Digest string `json:"sha256"`
	Repo   string `json:"repo"`
	Bay    string `json:"bay_id"`
}

func publicRepo(s string) bool {
	if len(s) > 2048 || strings.ContainsAny(s, "\\?#") {
		return false
	}
	u, err := url.Parse(s)
	if err != nil || u.Scheme != "https" || u.User != nil || len(u.Path) < 2 {
		return false
	}
	for _, r := range s {
		if r < 33 || r > 126 {
			return false
		}
	}
	for _, r := range u.Path {
		if r < 32 || r == 127 {
			return false
		}
	}
	host := strings.ToLower(u.Hostname())
	parts := strings.Split(host, ".")
	if len(host) > 253 || len(parts) < 2 || net.ParseIP(host) != nil {
		return false
	}
	for _, part := range parts {
		if !dnsLabel.MatchString(part) {
			return false
		}
	}
	tld := parts[len(parts)-1]
	if tld == "localhost" || tld == "local" || tld == "internal" || (tld[0] >= '0' && tld[0] <= '9') {
		return false
	}
	return true
}
func (a *recipeApproval) matches(e entry) bool {
	return a != nil && e.Kind == "bay" && a.Digest == e.Digest && a.Repo == e.Repo && a.Bay == e.Bay
}
func (s store) setRecipe(t *tree, args []string) error {
	f := flags("recipe")
	repo := f.String("repo", "", "public HTTPS repository")
	digest := f.String("digest", "", "recipe SHA-256")
	clear := f.Bool("clear", false, "remove recipe metadata")
	if err := f.Parse(args); err != nil {
		return err
	}
	if f.NArg() != 1 || (*clear && (*repo != "" || *digest != "")) || (!*clear && (!publicRepo(*repo) || !digestPattern.MatchString(*digest))) {
		return errors.New("usage: recipe (--repo HTTPS_URL --digest SHA256 | --clear) ENTRY")
	}
	i := t.index(f.Arg(0))
	if i < 0 || t.Entries[i].Kind != "bay" {
		return errors.New("expected a Bay entry ID")
	}
	e := &t.Entries[i]
	if e.Digest == *digest && e.Repo == *repo {
		return nil
	}
	e.Digest, e.Repo = *digest, *repo
	if err := s.revoke(e.ID); err != nil {
		return err
	}
	return save(s.path, t)
}
func (s store) revoke(id string) error {
	b, err := s.bindings()
	if err != nil {
		return err
	}
	if _, ok := b[id]; !ok {
		return nil
	}
	delete(b, id)
	return s.saveBindings(b)
}

// Read once from the opened inode. Check the pin over exactly the bytes that
// will be passed to Bay, not over one pathname lookup before a second open.
func verifiedRecipe(path, digest string) ([]byte, error) {
	if !filepath.IsAbs(path) {
		return nil, errors.New("reviewed recipe path must be absolute")
	}
	f, err := os.OpenFile(path, os.O_RDONLY|syscall.O_NOFOLLOW|syscall.O_NONBLOCK, 0)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	st, err := f.Stat()
	if err != nil {
		return nil, err
	}
	const limit = 64 << 10
	if !st.Mode().IsRegular() || st.Size() > limit {
		return nil, errors.New("recipe must be a regular file of at most 64 KiB")
	}
	b, err := io.ReadAll(io.LimitReader(f, limit+1))
	if err != nil {
		return nil, err
	}
	sum := sha256.Sum256(b)
	if len(b) > limit || hex.EncodeToString(sum[:]) != digest {
		return nil, errors.New("reviewed recipe bytes do not match the pinned SHA-256")
	}
	var meta struct {
		Version int    `json:"version"`
		Image   string `json:"image"`
	}
	if json.Unmarshal(b, &meta) != nil || meta.Version != 1 || !digestPattern.MatchString(meta.Image) {
		return nil, errors.New("reviewed v1 Bay recipe must pin an image digest")
	}
	return b, nil
}
func (s store) bindRecipe(e entry, args []string) error {
	if len(args) != 1 || e.Kind != "bay" || e.Digest == "" {
		return errors.New("usage: bind-recipe ENTRY /absolute/reviewed.json (set portable recipe first)")
	}
	if _, err := verifiedRecipe(args[0], e.Digest); err != nil {
		return err
	}
	b, err := s.bindings()
	if err != nil {
		return err
	}
	b[e.ID] = binding{Recipe: &recipeApproval{Path: args[0], Digest: e.Digest, Repo: e.Repo, Bay: e.Bay}}
	return s.saveBindings(b)
}
func (s store) enroll(selected entry, shown *recipeApproval, out io.Writer) error {
	if selected.Kind != "bay" || selected.Digest == "" {
		return errors.New("fresh enrollment requires a Bay leaf with a pinned recipe")
	}
	t, err := s.load()
	if err != nil {
		return err
	}
	i := t.index(selected.ID)
	if i < 0 || t.Entries[i].Bay != selected.Bay || t.Entries[i].Repo != selected.Repo || t.Entries[i].Digest != selected.Digest {
		return errors.New("portable recipe changed; review and bind again")
	}
	b, err := s.bindings()
	if err != nil {
		return err
	}
	a := b[selected.ID].Recipe
	if !a.matches(selected) || shown == nil || *shown != *a {
		return errors.New("no matching approval for this Bay ID, repo and recipe digest; use bind-recipe")
	}
	raw, err := verifiedRecipe(a.Path, a.Digest)
	if err != nil {
		return err
	}
	phases, err := bayPhases()
	if err != nil {
		return fmt.Errorf("cannot verify absence in Bay registry: %w", err)
	}
	if _, ok := phases[a.Bay]; ok {
		return fmt.Errorf("Bay project %q is already registered; restore/repair it instead of enrolling", a.Bay)
	}
	// Anonymous private regular file: even an edit to the source while Bay
	// starts cannot substitute different bytes. The kernel cleans it on exit.
	tmp, err := os.CreateTemp(s.private, ".recipe-*")
	if err != nil {
		return err
	}
	defer tmp.Close()
	if err = os.Remove(tmp.Name()); err != nil {
		return err
	}
	if _, err = tmp.Write(raw); err != nil {
		return err
	}
	if err = tmp.Chmod(0400); err != nil {
		return err
	}
	// The child inherits only a read-only description at offset zero.
	reviewed, err := os.Open(fmt.Sprintf("/proc/self/fd/%d", tmp.Fd()))
	if err != nil {
		return err
	}
	defer reviewed.Close()
	p, err := bayPath()
	if err != nil {
		return err
	}
	cmd := exec.Command(p, "enroll", "--recipe", "/proc/self/fd/3", "--repo", a.Repo, a.Bay)
	cmd.ExtraFiles = []*os.File{reviewed}
	cmd.Stdin = os.Stdin
	cmd.Stdout = out
	cmd.Stderr = os.Stderr
	return cmd.Run()
}
