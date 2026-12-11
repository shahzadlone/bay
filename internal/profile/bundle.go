// Package profile publishes explicit, reviewed text-file mappings and applies
// immutable generations in a quiescent guest. No operation executes profile code.
package profile

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"path"
	"path/filepath"
	"regexp"
	"sort"
	"strings"
	"unicode"
	"unicode/utf8"
)

const (
	maxBundle = 8 << 20
	maxText   = 512 << 10
	maxTotal  = 4 << 20
	maxFiles  = 128
)

type mapping struct {
	From string `json:"from"`
	To   string `json:"to"`
	Mode string `json:"mode"`
}

type manifest struct {
	Version int       `json:"version"`
	Files   []mapping `json:"files"`
}

type entry struct {
	mapping
	Text string `json:"text"`
}

type bundle struct {
	Version int     `json:"version"`
	Files   entries `json:"files"`
}

type entries []entry

// Fail before allocating millions of entries from a compact malicious array.
func (v *entries) UnmarshalJSON(data []byte) error {
	d := json.NewDecoder(bytes.NewReader(data))
	token, err := d.Token()
	if err != nil || token != json.Delim('[') {
		return errors.New("expected profile entries")
	}
	files := entries{}
	for d.More() {
		if len(files) == maxFiles {
			return errors.New("too many profile entries")
		}
		var e entry
		if err := d.Decode(&e); err != nil {
			return err
		}
		files = append(files, e)
	}
	*v = files
	return nil
}

func digest(b []byte) string { h := sha256.Sum256(b); return hex.EncodeToString(h[:]) }

var (
	digestRE    = regexp.MustCompile(`^[a-f0-9]{64}$`)
	channelRE   = regexp.MustCompile(`^[a-z][a-z0-9_-]{0,63}$`)
	componentRE = regexp.MustCompile(`^[a-zA-Z0-9._+-]{1,128}$`)
	secretPath  = regexp.MustCompile(`(?i)^(\.bay($|[-.])|\.env($|\.)|\.git$|\.ssh$|\.gnupg$|\.netrc$|\.npmrc$|\.pypirc$|\.aws$|\.azure$|\.kube$|\.docker$|gcloud$|\.password-store$|keyrings?$|\.git-credentials$|credentials?($|[._-])|secrets?($|[._-])|tokens?($|[._-])|auth\.json$|auth\.ya?ml$|\.?mcp\.json$|id_(rsa|dsa|ecdsa|ed25519)|\.?(bash|zsh|python)_history$|sessions?$|transcripts?$)|\.(pem|key|p12|pfx|kdbx|sqlite3?|db)$`)
	secretText  = regexp.MustCompile(`(?i)(-----BEGIN [^\n]*PRIVATE KEY|(?:sk-(?:[A-Za-z0-9_-]{12,})|gh[pousr]_[a-zA-Z0-9]{12,}|github_pat_[a-zA-Z0-9_]{12,}|(?:AKIA|ASIA)[A-Z0-9]{16}|xox[baprs]-[a-zA-Z0-9-]{10,}|AIza[a-zA-Z0-9_-]{30,})|(?:https?|ssh)://[^\s/@]+:[^\s/@]+@|authorization["']?\s*[:=]|\bbearer\s+[a-z0-9._/+=-]{6,}|(?:api[_-]?key|password|passwd|passphrase|(?:access|refresh|auth|session)[_-]?token|(?:client|api)[_-]?secret|secret|secret_access_key|token|private[_-]?key|mcpServers)["']?\s*[:=]\s*[^\s,}]|\[credential(?:\s|\])|credential\.helper)`)
)

func safePath(s string) bool {
	if len(s) == 0 || len(s) > 512 || strings.Count(s, "/") > 15 {
		return false
	}
	for _, c := range strings.Split(s, "/") {
		if !componentRE.MatchString(c) || c == "." || c == ".." || c == ".envrc" || secretPath.MatchString(c) || secretText.MatchString(c) {
			return false
		}
	}
	return true
}

func validMapping(m mapping) error {
	if !safePath(m.From) || !safePath(m.To) {
		return errors.New("invalid, reserved or credential-related profile path")
	}
	if m.Mode != "managed" && m.Mode != "seed" {
		return errors.New("mode must be managed or seed")
	}
	return nil
}

func validText(s string) error {
	if len(s) > maxText || !utf8.ValidString(s) {
		return errors.New("expected bounded UTF-8 text")
	}
	for _, r := range s {
		if r != '\n' && r != '\t' && !unicode.IsPrint(r) {
			return errors.New("hidden/control characters are not profile content")
		}
	}
	if secretText.MatchString(s) {
		return errors.New("credential-like content blocked (contents withheld)")
	}
	return nil
}

func (b *bundle) validate() error {
	if b.Version != 1 || b.Files == nil || len(b.Files) > maxFiles {
		return errors.New("unsupported or oversized profile")
	}
	targets := make(map[string]bool, len(b.Files))
	total := 0
	for i, e := range b.Files {
		if err := validMapping(e.mapping); err != nil {
			return err
		}
		if err := validText(e.Text); err != nil {
			return fmt.Errorf("%s: %w", e.To, err)
		}
		if i > 0 && b.Files[i-1].To >= e.To {
			return errors.New("duplicate or unsorted targets")
		}
		for p := path.Dir(e.To); p != "."; p = path.Dir(p) {
			if targets[p] {
				return errors.New("target conflicts with a parent file")
			}
		}
		targets[e.To] = true
		total += len(e.Text)
	}
	if total > maxTotal {
		return errors.New("profile exceeds total text limit")
	}
	return nil
}

// A bundle has exactly one encoding. This also rejects duplicate fields,
// unknown/missing fields, trailing data and ambiguous Unicode encodings.
func parseBundle(data []byte, want string) (*bundle, error) {
	if len(data) > maxBundle || (want != "" && (!digestRE.MatchString(want) || digest(data) != want)) {
		return nil, errors.New("profile digest or size mismatch")
	}
	var b bundle
	if err := json.Unmarshal(data, &b); err != nil {
		return nil, errors.New("invalid profile artifact")
	}
	if err := b.validate(); err != nil {
		return nil, err
	}
	canonical, err := json.Marshal(&b)
	if err != nil || !bytes.Equal(canonical, data) {
		return nil, errors.New("noncanonical profile artifact")
	}
	return &b, nil
}

// The human-edited manifest may have whitespace and arbitrary field order,
// but not duplicate keys or case aliases accepted by encoding/json by default.
func decodeManifest(data []byte) (manifest, error) {
	var m manifest
	if !utf8.Valid(data) {
		return m, errors.New("invalid manifest encoding")
	}
	d := json.NewDecoder(bytes.NewReader(data))
	var objs []map[string]bool
	for {
		t, err := d.Token()
		if err == io.EOF {
			break
		}
		if err != nil {
			return m, errors.New("invalid manifest JSON")
		}
		switch v := t.(type) {
		case json.Delim:
			switch v {
			case '{':
				objs = append(objs, map[string]bool{})
			case '}':
				objs = objs[:len(objs)-1]
			case '[':
				objs = append(objs, nil)
			case ']':
				objs = objs[:len(objs)-1]
			}
		case string:
			if len(objs) == 0 || objs[len(objs)-1] == nil {
				continue
			}
			// All object string values are mapping fields; consume the value
			// together with its key so values are never mistaken for keys.
			o := objs[len(objs)-1]
			if o[v] {
				return m, errors.New("duplicate manifest key")
			}
			o[v] = true
			switch v {
			case "version", "files":
			case "from", "to", "mode":
				val, err := d.Token()
				if _, ok := val.(string); err != nil || !ok {
					return m, errors.New("invalid mapping field")
				}
			default:
				return m, errors.New("unknown manifest field")
			}
		}
	}
	d = json.NewDecoder(bytes.NewReader(data))
	d.DisallowUnknownFields()
	if err := d.Decode(&m); err != nil || m.Version != 1 || m.Files == nil || len(m.Files) > maxFiles {
		return m, errors.New("invalid version 1 file manifest")
	}
	if _, err := d.Token(); err != io.EOF {
		return m, errors.New("trailing manifest data")
	}
	return m, nil
}

func explicitPath(name string) bool {
	for _, c := range strings.Split(name, "/") {
		if c == ".." {
			return false
		}
	}
	abs, err := filepath.Abs(name)
	if err != nil {
		return false
	}
	for _, c := range strings.Split(abs, "/") {
		if secretPath.MatchString(c) {
			return false
		}
	}
	return safePath(filepath.Base(name))
}

func capture(name string) ([]byte, *bundle, error) {
	if !explicitPath(name) {
		return nil, nil, errors.New("invalid manifest path")
	}
	d, err := absDir(filepath.Dir(name))
	if err != nil {
		return nil, nil, err
	}
	defer d.Close()
	data, err := readFile(d, filepath.Base(name), 64<<10)
	if err != nil {
		return nil, nil, err
	}
	m, err := decodeManifest(data)
	if err != nil {
		return nil, nil, err
	}
	b := &bundle{Version: 1, Files: make([]entry, 0, len(m.Files))}
	total := 0
	for _, f := range m.Files {
		if err := validMapping(f); err != nil {
			return nil, nil, err
		}
		text, err := readFile(d, f.From, maxText)
		if err != nil {
			return nil, nil, err
		}
		total += len(text)
		if total > maxTotal {
			return nil, nil, errors.New("profile exceeds total text limit")
		}
		b.Files = append(b.Files, entry{f, string(text)})
	}
	sort.Slice(b.Files, func(i, j int) bool { return b.Files[i].To < b.Files[j].To })
	if err := b.validate(); err != nil {
		return nil, nil, err
	}
	data, err = json.Marshal(b)
	if err == nil && len(data) > maxBundle {
		err = errors.New("encoded profile exceeds size limit")
	}
	return data, b, err
}

func byTarget(b *bundle) map[string]entry {
	m := map[string]entry{}
	if b != nil {
		for _, e := range b.Files {
			m[e.To] = e
		}
	}
	return m
}
