package workflow

import (
	"bytes"
	"crypto/rand"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math"
	"os"
	"path/filepath"
	"strings"

	"bay.local/bay/internal/core"
)

type fingerprint struct {
	Head string `json:"parent_head"`
	Tree string `json:"worktree"`
}

func parseFingerprint(raw string) (fingerprint, error) {
	parts := strings.Fields(raw)
	if len(parts) != 2 || !oid(parts[0]) || !oid(parts[1]) || len(parts[0]) != len(parts[1]) {
		return fingerprint{}, errors.New("expected one commit parent and one worktree OID")
	}
	return fingerprint{parts[0], parts[1]}, nil
}

func bundleIdentity(bare string) (fingerprint, string, error) {
	var b bytes.Buffer
	if err := runGit(bare, "", "", "", &bounded{&b, 256}, "log", "--no-show-signature", "-1", "--format=%H %P %T", "refs/heads/checkpoint"); err != nil {
		return fingerprint{}, "", err
	}
	commit, raw, ok := strings.Cut(b.String(), " ")
	if !ok || !oid(commit) {
		return fingerprint{}, "", errors.New("invalid local checkpoint commit")
	}
	state, err := parseFingerprint(raw)
	return state, commit, err
}

// Ref names sort in capture order without trusting the wall clock. The random suffix
// prevents namespace collisions after registry loss or creation on another controller.
func validatePrefix(id, remote, prefix string) error {
	if !strings.HasSuffix(prefix, "-") {
		return errors.New("approved autosave prefix must end in a hyphen")
	}
	return validateDestination(id, remote, prefix+"0000000000000000-000000000000000000000000")
}

type autosave struct {
	Sequence      uint64       `json:"sequence"`
	Fingerprint   fingerprint  `json:"fingerprint"`
	Bundle        string       `json:"bundle_sha256,omitempty"`
	Status        string       `json:"publication"`
	URL           string       `json:"url,omitempty"`
	Ref           string       `json:"ref,omitempty"`
	LastConfirmed *receipt     `json:"last_confirmed,omitempty"`
}

// Resolve the authoritative push journal, including when the process died between a
// push and the next timer tick. Preserve the previous confirmation on an uncertain push.
func readAutosave(dir string) (autosave, error) {
	var a autosave
	raw, err := os.ReadFile(filepath.Join(dir, "autosave.json"))
	if errors.Is(err, os.ErrNotExist) {
		a.Status = "never-captured"
		return a, nil
	}
	if err != nil {
		return a, err
	}
	if err = json.Unmarshal(raw, &a); err != nil {
		return a, err
	}
	if a.Sequence == 0 || !core.ValidDigest(a.Bundle) || !oid(a.Fingerprint.Head) || !oid(a.Fingerprint.Tree) {
		return a, errors.New("invalid autosave checkpoint record")
	}
	if a.Ref == "" {
		return a, nil
	}
	raw, err = os.ReadFile(receiptPath(dir, a.Ref))
	if errors.Is(err, os.ErrNotExist) {
		return a, nil // recorded local capture; publication never reached intent
	}
	if err != nil {
		return a, err
	}
	var r receipt
	if err = json.Unmarshal(raw, &r); err != nil {
		return a, err
	}
	if r.URL != a.URL || r.Ref != a.Ref || r.Bundle != a.Bundle || (r.Status != "confirmed" && r.Status != "attempted-unconfirmed") {
		return a, errors.New("autosave publication receipt mismatch")
	}
	a.Status = r.Status
	if r.Status == "confirmed" {
		a.LastConfirmed = &r
	}
	return a, nil
}

func (a autosave) unchanged(dir string, out io.Writer) error {
	info, err := os.Stat(filepath.Join(dir, a.Bundle+".bundle"))
	if err != nil || !info.Mode().IsRegular() || info.Size() == 0 {
		return errors.New("unchanged, but the recorded local bundle is unavailable; inspect checkpoint --status and restore the backup")
	}
	_, err = fmt.Fprintf(out, "unchanged; no capture or push; publication=%s\n", a.Status)
	if err == nil && (a.Status == "not-attempted" || a.Status == "attempted-unconfirmed") {
		return errors.New("last autosave was not confirmed; inspect checkpoint --status; refusing automatic replay")
	}
	return err
}

func (a autosave) record(dir string, key fingerprint, sum, remote, prefix, network string) (autosave, error) {
	if a.Sequence == math.MaxUint64 {
		return a, errors.New("autosave sequence exhausted")
	}
	a.Sequence++
	a.Fingerprint, a.Bundle = key, sum
	a.URL, a.Ref = "", ""
	switch {
	case remote == "":
		a.Status = "local-only"
	case network == "off":
		a.Status = "strict-off" // no pending upload or approved target survives this tick
	default:
		var nonce [12]byte
		if _, err := rand.Read(nonce[:]); err != nil {
			return a, err
		}
		a.Status, a.URL = "not-attempted", remote
		a.Ref = fmt.Sprintf("%s%016x-%x", prefix, a.Sequence, nonce)
	}
	return a, writeJSON(filepath.Join(dir, "autosave.json"), a)
}
