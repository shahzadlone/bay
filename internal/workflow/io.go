// Package workflow implements operator-initiated data handoffs, never guest-initiated host operations.
package workflow

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"sort"
	"strings"

	"bay.local/bay/internal/core"
	"bay.local/bay/internal/msb"
)

const helper = "/usr/local/bin/bay-guest"
const bundleLimit = 512 << 20
const patchLimit = 64 << 20

func flags(name string) *flag.FlagSet {
	f := flag.NewFlagSet(name, flag.ContinueOnError)
	f.SetOutput(io.Discard)
	return f
}
func parse(f *flag.FlagSet, args []string) error {
	if err := f.Parse(args); err != nil {
		return err
	}
	if f.NArg() != 0 {
		return fmt.Errorf("unexpected arguments to %s", f.Name())
	}
	return nil
}
func Run(s *core.Store, d *msb.Driver, args []string, out io.Writer) error {
	if len(args) > 0 {
		switch args[0] {
		case "checkpoint":
			return checkpoint(s, d, args[1:], out)
		case "worker":
			return worker(s, d, args[1:], out)
		}
	}
	return errors.New("expected checkpoint or worker")
}

// Consistent ordering even when unrelated callers swap --parent and --id.
func locked(s *core.Store, ids []string, fn func() error) error {
	sort.Strings(ids)
	for i, id := range ids {
		if i > 0 && id == ids[i-1] {
			return errors.New("worker and parent IDs must differ")
		}
		u, e := s.Lock(id)
		if e != nil {
			return e
		}
		defer u()
	}
	return fn()
}
func requireRunning(d *msb.Driver, p *core.Project) error {
	if p.Phase != "running" {
		return errors.New("operation requires a running, enrolled project; open it first")
	}
	state, e := d.State(p.VM)
	if e != nil {
		return e
	}
	if state != "running" {
		return fmt.Errorf("project VM is %s, not running", state)
	}
	return nil
}

type bounded struct {
	w         io.Writer
	remaining int64
}

func (b *bounded) Write(p []byte) (int, error) {
	if int64(len(p)) > b.remaining {
		return 0, errors.New("guest output exceeds workflow size limit")
	}
	n, e := b.w.Write(p)
	b.remaining -= int64(n)
	return n, e
}

type diagnostic struct{ data bytes.Buffer }

func (b *diagnostic) Write(p []byte) (int, error) {
	n := min(len(p), 2048-b.data.Len())
	b.data.Write(p[:n])
	return len(p), nil
}
func call(d *msb.Driver, vm string, args []string, in io.Reader, out io.Writer) error {
	var stderr diagnostic
	e := d.Exec(vm, append([]string{helper}, args...), in, out, &stderr, false)
	if e != nil && stderr.data.Len() != 0 {
		return fmt.Errorf("%w (guest %s: %+q)", e, args[0], stderr.data.String())
	}
	return e
}
func text(d *msb.Driver, vm string, args ...string) (string, error) {
	var b bytes.Buffer
	e := call(d, vm, args, nil, &bounded{&b, 16 << 10})
	return strings.TrimSpace(b.String()), e
}
func oid(s string) bool {
	if len(s) != 40 && len(s) != 64 {
		return false
	}
	for _, c := range s {
		if !(c >= '0' && c <= '9' || c >= 'a' && c <= 'f') {
			return false
		}
	}
	return true
}
func head(d *msb.Driver, vm string) (string, error) {
	raw, e := text(d, vm, "inspect")
	if e != nil {
		return "", e
	}
	var v struct {
		Head string `json:"head"`
	}
	if json.Unmarshal([]byte(raw), &v) != nil || !oid(v.Head) {
		return "", errors.New("guest did not report a valid checked-out commit")
	}
	return v.Head, nil
}

func privateDir(path string) error { return os.MkdirAll(path, 0700) }

// Publish only a complete, synced stream under its actual digest. No guest-controlled filename.
func capture(dir, ext string, max int64, generate func(io.Writer) error) (string, string, error) {
	if e := privateDir(dir); e != nil {
		return "", "", e
	}
	f, e := os.CreateTemp(dir, ".stream-")
	if e != nil {
		return "", "", e
	}
	defer os.Remove(f.Name())
	defer f.Close()
	h := sha256.New()
	if e = generate(&bounded{io.MultiWriter(f, h), max}); e != nil {
		return "", "", e
	}
	if e = f.Sync(); e != nil {
		return "", "", e
	}
	if e = f.Close(); e != nil {
		return "", "", e
	}
	sum := hex.EncodeToString(h.Sum(nil))
	dest := filepath.Join(dir, sum+ext)
	if e = os.Rename(f.Name(), dest); e != nil {
		return "", "", e
	}
	if e = core.SyncDir(dir); e != nil {
		return "", "", e
	}
	return sum, dest, nil
}
func openPatch(dir, digest string) (*os.File, error) {
	if !core.ValidDigest(digest) {
		return nil, errors.New("expected a full SHA-256 patch digest")
	}
	f, e := os.Open(filepath.Join(dir, digest+".patch"))
	if e != nil {
		return nil, e
	}
	h := sha256.New()
	n, e := io.Copy(h, io.LimitReader(f, patchLimit+1))
	if e == nil && (n > patchLimit || hex.EncodeToString(h.Sum(nil)) != digest) {
		e = errors.New("result digest or size mismatch")
	}
	if e == nil {
		_, e = f.Seek(0, 0)
	}
	if e != nil {
		f.Close()
		return nil, e
	}
	return f, nil
}
