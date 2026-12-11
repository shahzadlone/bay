// Package msb runs only the pinned local microsandbox CLI in a private registry.
package msb

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"syscall"
	"time"
)

type Driver struct{ Root string }

const msbSHA = "bf62cd2341690ae109d95f43dc1e7fffc5c2848710e28c40556e51d9e97b430a"
const firmwareSHA = "2b7ac057570c7b83ea418ddb88e5b6f1767427c3bf341837cc47123fdc83e161"

func hashFile(path string) (string, error) {
	f, e := os.Open(path)
	if e != nil {
		return "", e
	}
	defer f.Close()
	h := sha256.New()
	if _, e = io.Copy(h, f); e != nil {
		return "", e
	}
	return hex.EncodeToString(h.Sum(nil)), nil
}

// Release artifacts can be shared read-only. A change of inode or ctime invalidates verification.
type stamp struct {
	dev, ino uint64
	changed  syscall.Timespec
	digest   string
}

var verified sync.Map

func pin(path, sha string) error {
	if !filepath.IsAbs(path) {
		return fmt.Errorf("msb: expected an absolute path to %s", path)
	}
	st, e := os.Stat(path)
	if e != nil {
		return e
	}
	if !st.Mode().IsRegular() {
		return fmt.Errorf("not a regular file: %s", path)
	}
	s := st.Sys().(*syscall.Stat_t)
	key := stamp{s.Dev, s.Ino, s.Ctim, sha}
	if v, _ := verified.Load(path); v == key {
		return nil
	}
	actual, e := hashFile(path)
	if e != nil {
		return e
	}
	if actual != sha {
		return fmt.Errorf("SHA-256 mismatch for %s (expected %s, got %s)", path, sha, actual)
	}
	verified.Store(path, key)
	return nil
}
func private(path string, create bool) error {
	if create {
		if e := os.Mkdir(path, 0700); e != nil && !os.IsExist(e) {
			return e
		}
	}
	s, e := os.Lstat(path)
	if e != nil {
		return e
	}
	if !s.IsDir() || s.Mode().Perm()&0077 != 0 || int(s.Sys().(*syscall.Stat_t).Uid) != os.Geteuid() {
		return fmt.Errorf("unsafe runtime directory (must be private and owned): %s", path)
	}
	return nil
}
func link(target, path string) error {
	if e := os.Symlink(target, path); e == nil {
		return nil
	} else if !os.IsExist(e) {
		return e
	}
	v, e := os.Readlink(path)
	if e != nil {
		return e
	}
	if v != target {
		return fmt.Errorf("unexpected link %s -> %s", path, v)
	}
	return nil
}

type installation struct{ bin, base, short, home string }

func (d *Driver) setup() (installation, error) {
	var i installation
	if runtime.GOOS != "linux" || runtime.GOARCH != "amd64" {
		return i, errors.New("Bay runtime requires Linux x86_64")
	}
	if !filepath.IsAbs(d.Root) {
		return i, errors.New("Bay registry root must be absolute")
	}
	root, e := filepath.EvalSymlinks(d.Root)
	if e != nil {
		return i, e
	}
	if e = private(root, false); e != nil {
		return i, e
	}
	i.bin = os.Getenv("BAY_MSB")
	if i.bin == "" {
		return i, errors.New("set BAY_MSB to the absolute pinned microsandbox v0.8.4 executable")
	}
	if e = pin(i.bin, msbSHA); e != nil {
		return i, e
	}
	fw := os.Getenv("BAY_MSB_FIRMWARE")
	if fw == "" {
		fw = filepath.Join(filepath.Dir(i.bin), "libkrunfw.so.5.6.1")
	}
	if e = pin(fw, firmwareSHA); e != nil {
		return i, e
	}
	i.base = filepath.Join(root, "runtime")
	i.home = filepath.Join(i.base, "home")
	lib := filepath.Join(i.base, "lib")
	for _, p := range []string{i.base, i.home, lib, filepath.Join(i.base, "images"), filepath.Join(i.base, "tmp")} {
		if e = private(p, true); e != nil {
			return i, e
		}
	}
	// Keep backing paths stable through a reboot: only this short, reproducible alias lives in /tmp.
	sum := sha256.Sum256([]byte(fmt.Sprintf("%d:%s", os.Geteuid(), root)))
	alias := fmt.Sprintf("/tmp/b%x", sum[:8])
	if e = private(alias, true); e != nil {
		return i, e
	}
	i.short = filepath.Join(alias, "m")
	for _, pair := range [][2]string{{i.base, i.short}, {fw, filepath.Join(lib, "libkrunfw.so.5")}, {"libkrunfw.so.5", filepath.Join(lib, "libkrunfw.so")}} {
		if e = link(pair[0], pair[1]); e != nil {
			return i, e
		}
	}
	return i, nil
}
func (i installation) command(ctx context.Context, args ...string) *exec.Cmd {
	cmd := exec.CommandContext(ctx, i.bin, args...)
	cmd.Dir = i.home
	cmd.Env = []string{"HOME=" + i.home, "MSB_HOME=" + i.short, "TMPDIR=" + filepath.Join(i.base, "tmp"), "PATH=/usr/bin:/bin", "LANG=C.UTF-8", "TERM=" + os.Getenv("TERM")}
	return cmd
}

type bounded struct {
	buf bytes.Buffer
	max int
}

func (b *bounded) Write(p []byte) (int, error) {
	n := len(p)
	left := b.max - b.buf.Len()
	if left > 0 {
		b.buf.Write(p[:min(n, left)])
	}
	return n, nil
}
func (i installation) run(args ...string) ([]byte, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	defer cancel()
	cmd := i.command(ctx, args...)
	out := bounded{max: 4 << 20}
	errout := bounded{max: 8 << 10}
	cmd.Stdout = &out
	cmd.Stderr = &errout
	e := cmd.Run()
	if e != nil {
		command := args[0]
		if command == "--local" {
			command = args[1]
		}
		return nil, fmt.Errorf("msb %s: %w: %s", command, e, strings.TrimSpace(errout.buf.String()))
	}
	if out.buf.Len() == out.max {
		return nil, errors.New("msb reply exceeds limit")
	}
	return out.buf.Bytes(), nil
}
func (i installation) locked(fn func() error) error {
	f, e := os.OpenFile(filepath.Join(i.base, "admission.lock"), os.O_RDWR|os.O_CREATE, 0600)
	if e != nil {
		return e
	}
	defer f.Close()
	if e = syscall.Flock(int(f.Fd()), syscall.LOCK_EX); e != nil {
		return e
	}
	return fn()
}
