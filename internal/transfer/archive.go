package transfer

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/url"
	"os"
	"path"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
	"unicode/utf8"

	"bay.local/bay/internal/core"
)

const (
	image       = 'I'
	profileBlob = 'P'
	snapshot    = 'S'
	metadata    = 'M'
	maxProjects = 256
	native      = "microsandbox/0.8.4:file-disk"
)

func limit(k byte) int64 {
	switch k {
	case image:
		return 32 << 30
	case snapshot:
		return 8 << 30
	case profileBlob:
		return 8 << 20
	case metadata:
		return 1 << 20
	}
	return 0
}

type object struct {
	Kind   string `json:"kind"`
	Size   int64  `json:"bytes"`
	Digest string `json:"sha256"`
}

// Enforce array limits before encoding/json can expand a small input such
// as [{},{},...] into hundreds of thousands of full-sized Go structs.
type projectList []portable
type objectList []object
type argumentList []string
type nativeMap map[string]string

func nativeKind(kind string) bool { return kind == "omp" || kind == "pi" }
func nativeUUID(id string) bool {
	return len(id) == 36 && id[8] == '-' && id[13] == '-' && id[18] == '-' && id[23] == '-' && validHex(id[:8], 8) && validHex(id[9:13], 4) && validHex(id[14:18], 4) && validHex(id[19:23], 4) && validHex(id[24:], 12)
}
func guestCwd(s string) bool {
	return utf8.ValidString(s) && len(s) <= 4096 && path.Clean(s) == s && (s == "/work/repo" || strings.HasPrefix(s, "/work/repo/")) && strings.IndexFunc(s, func(r rune) bool { return r < 32 || r == 127 }) < 0
}
func (c *nativeMap) UnmarshalJSON(b []byte) error {
	d := json.NewDecoder(bytes.NewReader(b))
	token, e := d.Token()
	if e != nil || token != json.Delim('{') {
		return errors.New("expected a native selection map")
	}
	m := make(nativeMap, 2)
	for d.More() {
		t, e := d.Token()
		kind, ok := t.(string)
		if e != nil || !ok || !nativeKind(kind) || m[kind] != "" {
			return errors.New("invalid or duplicate native adapter")
		}
		var value string
		if e = d.Decode(&value); e != nil || value == "" || len(value) > 4096 {
			return errors.New("invalid native selection value")
		}
		m[kind] = value
	}
	if _, e = d.Token(); e != nil {
		return e
	}
	*c = m
	return nil
}

func decodeList[T any](b []byte, maxCount int) ([]T, error) {
	d := json.NewDecoder(bytes.NewReader(b))
	token, e := d.Token()
	if e != nil || token != json.Delim('[') {
		return nil, errors.New("expected a manifest list")
	}
	var items []T
	for d.More() {
		if len(items) == maxCount {
			return nil, errors.New("manifest list exceeds item limit")
		}
		var item T
		if e = d.Decode(&item); e != nil {
			return nil, e
		}
		items = append(items, item)
	}
	_, e = d.Token()
	return items, e
}
func (l *projectList) UnmarshalJSON(b []byte) error {
	v, e := decodeList[portable](b, maxProjects)
	*l = v
	return e
}
func (l *objectList) UnmarshalJSON(b []byte) error {
	v, e := decodeList[object](b, 3*maxProjects)
	*l = v
	return e
}
func (l *argumentList) UnmarshalJSON(b []byte) error {
	v, e := decodeList[string](b, 128)
	*l = v
	return e
}

type portable struct {
	ID            string       `json:"id"`
	Generation    uint64       `json:"generation"`
	Image         string       `json:"image"`
	Applied       string       `json:"applied,omitempty"`
	Wanted        string       `json:"wanted,omitempty"`
	Snapshot      string       `json:"disk_snapshot"`
	Memory        int          `json:"memory_mib"`
	CPUs          int          `json:"cpus"`
	DiskGiB       int          `json:"disk_gib,omitempty"`
	Cwd           string       `json:"guest_cwd"`
	Repo          string       `json:"public_remote,omitempty"`
	Revision      string       `json:"enrolled_revision,omitempty"`
	Conversation  string       `json:"conversation,omitempty"`
	EntryKind     string       `json:"entry_kind"`
	Entry         argumentList `json:"entry_argv,omitempty"`
	Conversations nativeMap    `json:"conversations,omitempty"`
	EntryCwds     nativeMap    `json:"entry_cwds,omitempty"`
}
type manifest struct {
	Version     int         `json:"version"`
	Source      string      `json:"source_owner"`
	Destination string      `json:"destination_owner,omitempty"`
	Arch        string      `json:"architecture"`
	Native      string      `json:"snapshot_format"`
	RootMiB     int         `json:"root_disk_mib"`
	Network     string      `json:"restore_network"`
	Projects    projectList `json:"projects"`
	Objects     objectList  `json:"objects"`
}

func newManifest(src, dest string) manifest {
	return manifest{Version: 1, Source: src, Destination: dest, Arch: runtime.GOARCH, Native: native, RootMiB: 2048, Network: "off"}
}
func validHex(s string, n int) bool {
	if len(s) != n {
		return false
	}
	for i := range len(s) {
		c := s[i]
		if !(c >= '0' && c <= '9' || c >= 'a' && c <= 'f') {
			return false
		}
	}
	return true
}
func text(s string, n int) bool {
	return len(s) <= n && utf8.ValidString(s) && !strings.ContainsAny(s, "\x00\n\r")
}
func safeRemote(s string) bool {
	if s == "" {
		return true
	}
	u, e := url.Parse(s)
	return e == nil && text(s, 4096) && u.Scheme == "https" && u.Hostname() != "" && u.User == nil && u.RawQuery == "" && !u.ForceQuery && u.Fragment == ""
}
func (p portable) valid() bool {
	if !core.ValidID(p.ID) || p.Generation == 0 || !core.ValidDigest(p.Image) || !core.ValidDigest(p.Snapshot) || p.Applied != "" && !core.ValidDigest(p.Applied) {
		return false
	}
	if p.Wanted != "" && !core.ValidDigest(p.Wanted) && !(strings.HasPrefix(p.Wanted, "@") && core.ValidID(p.Wanted[1:])) {
		return false
	}
	if p.Memory < 128 || p.Memory > 16384 || p.CPUs < 1 || p.CPUs > 16 || !safeRemote(p.Repo) || p.Revision != "" && !validHex(p.Revision, 40) && !validHex(p.Revision, 64) {
		return false
	}
	if p.DiskGiB != 0 && !core.ValidDiskGiB(p.DiskGiB) {
		return false
	}
	if !guestCwd(p.Cwd) || !text(p.Conversation, 256) || strings.ContainsAny(p.Conversation, "/\\") || p.Conversation == "." || p.Conversation == ".." {
		return false
	}
	if nativeKind(p.EntryKind) && p.Conversation != "" && !nativeUUID(p.Conversation) {
		return false
	}
	for kind, id := range p.Conversations {
		if !nativeKind(kind) || !nativeUUID(id) || kind == p.EntryKind && id != p.Conversation {
			return false
		}
	}
	for kind, cwd := range p.EntryCwds {
		if !nativeKind(kind) || !guestCwd(cwd) || kind == p.EntryKind && cwd != p.Cwd {
			return false
		}
	}
	if !slices.Contains([]string{"", "shell", "exec", "none", "omp", "pi"}, p.EntryKind) || len(p.Entry) > 128 {
		return false
	}
	for _, a := range p.Entry {
		if !utf8.ValidString(a) || len(a) > 16<<10 || strings.IndexByte(a, 0) >= 0 {
			return false
		}
	}
	return true
}
func (p portable) project(id, vm, owner string, gen uint64) *core.Project {
	return &core.Project{Version: 1, ID: id, VM: vm, Phase: "importing", Owner: owner, Generation: gen, Image: p.Image, Profile: p.Applied, Applied: p.Applied, Repo: p.Repo, Revision: p.Revision, Cwd: p.Cwd, EntryKind: p.EntryKind, Entry: p.Entry, Network: "off", CPUs: p.CPUs, Memory: p.Memory, DiskGiB: p.DiskGiB, Conversation: p.Conversation, Conversations: p.Conversations, EntryCwds: p.EntryCwds}
}
func objKey(k byte, d string) string { return string([]byte{k}) + d }
func (m *manifest) validate(actual []object) error {
	if m.Version != 1 || m.Arch != runtime.GOARCH || m.Native != native || m.RootMiB != 2048 || m.Network != "off" || !validHex(m.Source, 32) || m.Destination != "" && (!validHex(m.Destination, 32) || m.Destination == m.Source || len(m.Projects) != 1) {
		return errors.New("unsupported archive resources or ownership declaration")
	}
	if len(m.Projects) == 0 || len(m.Projects) > maxProjects || len(m.Objects) > maxProjects*3 || !slices.Equal(m.Objects, actual) {
		return errors.New("archive inventory mismatch")
	}
	needed := make(map[string]bool)
	ids := make(map[string]bool)
	for _, p := range m.Projects {
		if !p.valid() || ids[p.ID] {
			return errors.New("invalid or duplicate portable project")
		}
		ids[p.ID] = true
		needed[objKey(snapshot, p.Snapshot)] = true
		needed[objKey(image, p.Image)] = true
		if p.Applied != "" {
			needed[objKey(profileBlob, p.Applied)] = true
		}
	}
	for _, o := range actual {
		if len(o.Kind) != 1 || o.Size < 1 || o.Size > limit(o.Kind[0]) || !core.ValidDigest(o.Digest) {
			return errors.New("invalid dependency descriptor")
		}
		key := o.Kind + o.Digest
		if _, ok := needed[key]; !ok {
			return errors.New("undeclared dependency")
		}
		needed[key] = false
	}
	for _, missing := range needed {
		if missing {
			return errors.New("missing required dependency")
		}
	}
	return nil
}
func header(w io.Writer, k byte, n int64) error {
	if n <= 0 || n > limit(k) {
		return fmt.Errorf("object %c outside size limit", k)
	}
	var h [9]byte
	h[0] = k
	binary.BigEndian.PutUint64(h[1:], uint64(n))
	return writeAll(w, h[:])
}
func readHeader(r io.Reader) (byte, int64, error) {
	var h [9]byte
	if _, e := io.ReadFull(r, h[:]); e != nil {
		return 0, 0, e
	}
	k := h[0]
	n := int64(binary.BigEndian.Uint64(h[1:]))
	if n <= 0 || n > limit(k) {
		return 0, 0, errors.New("invalid object type or size")
	}
	return k, n, nil
}
func writeObject(w io.Writer, k byte, n int64, r io.Reader, expected string) (object, error) {
	var o object
	if err := header(w, k, n); err != nil {
		return o, err
	}
	h := sha256.New()
	if _, e := io.CopyN(io.MultiWriter(w, h), r, n); e != nil {
		return o, e
	}
	var extra [1]byte
	if _, e := io.ReadFull(r, extra[:]); e != io.EOF {
		return o, errors.New("object changed while reading")
	}
	o = object{Kind: string([]byte{k}), Size: n, Digest: hex.EncodeToString(h.Sum(nil))}
	if expected != "" && expected != o.Digest {
		return object{}, errors.New("stored dependency digest mismatch")
	}
	return o, nil
}
func fileObject(w io.Writer, k byte, path, expected string) (object, error) {
	f, st, e := regular(path)
	if e != nil {
		return object{}, e
	}
	defer f.Close()
	return writeObject(w, k, st.Size(), f, expected)
}

type staged struct {
	manifest
	files     map[string]string
	signature string
}

// An empty stage hashes the stream without materializing any plaintext on disk.
func readArchiveFile(path string, key []byte, stage string) (*staged, error) {
	f, st, e := regular(path)
	if e != nil {
		return nil, e
	}
	defer f.Close()
	if st.Size() > maxPlain+(512<<20) {
		return nil, errors.New("encrypted archive exceeds size limit")
	}
	a, e := readArchive(f, key, stage)
	if e != nil {
		return nil, fmt.Errorf("verifying encrypted archive: %w", e)
	}
	return a, nil
}

func readObject(r io.Reader, k byte, n int64, dir string, index int) (object, string, error) {
	h := sha256.New()
	var name string
	if dir == "" {
		if _, e := io.CopyN(h, r, n); e != nil {
			return object{}, "", e
		}
	} else {
		if e := core.CheckSpace(dir, n); e != nil {
			return object{}, "", e
		}
		name = filepath.Join(dir, fmt.Sprintf("%d.blob", index))
		f, e := os.OpenFile(name, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0600)
		if e != nil {
			return object{}, "", e
		}
		_, e = io.CopyN(io.MultiWriter(f, h), r, n)
		if e == nil && k == image {
			e = f.Sync()
		}
		if ce := f.Close(); e == nil {
			e = ce
		}
		if e != nil {
			return object{}, "", e
		}
	}
	return object{Kind: string(k), Digest: hex.EncodeToString(h.Sum(nil)), Size: n}, name, nil
}

func readArchive(r io.Reader, key []byte, dir string) (*staged, error) {
	s, e := unseal(r, key)
	if e != nil {
		return nil, e
	}
	a := staged{files: make(map[string]string)}
	var actual []object
	for {
		k, n, e := readHeader(s)
		if e != nil {
			return nil, e
		}
		if k == metadata {
			b := make([]byte, n)
			if _, e = io.ReadFull(s, b); e != nil {
				return nil, e
			}
			var tail [1]byte
			if _, e = io.ReadFull(s, tail[:]); e != io.EOF {
				if e != nil {
					return nil, e
				}
				return nil, errors.New("trailing plaintext after manifest")
			}
			if e = json.Unmarshal(b, &a.manifest); e != nil {
				return nil, e
			}
			exact, e := json.Marshal(a.manifest)
			if e != nil || !bytes.Equal(exact, b) {
				return nil, errors.New("noncanonical or unknown manifest fields")
			}
			if e = a.validate(actual); e != nil {
				return nil, e
			}
			sum := sha256.Sum256(b)
			a.signature = hex.EncodeToString(sum[:])
			return &a, nil
		}
		if len(actual) >= maxProjects*3 {
			return nil, errors.New("too many dependencies")
		}
		o, name, e := readObject(s, k, n, dir, len(actual))
		if e != nil {
			return nil, e
		}
		actual = append(actual, o)
		if name != "" {
			a.files[objKey(k, o.Digest)] = name
		}
	}
}
