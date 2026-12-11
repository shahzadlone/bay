package profile

import (
	"bytes"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
)

// All nontrivial walks hold directory fds. The procfs spelling is used for
// single-component operations that Go 1.24 doesn't expose as *at calls.
func fdPath(f *os.File) string            { return "/proc/self/fd/" + strconv.Itoa(int(f.Fd())) }
func at(dir *os.File, leaf string) string { return fdPath(dir) + "/" + leaf }

func openAt(dir *os.File, leaf string, flags int) (*os.File, error) {
	fd, err := syscall.Openat(int(dir.Fd()), leaf, flags|syscall.O_NOFOLLOW|syscall.O_CLOEXEC, 0)
	if err != nil {
		return nil, &os.PathError{Op: "openat", Path: leaf, Err: err}
	}
	return os.NewFile(uintptr(fd), leaf), nil
}

// dirAt requires validated components. Even interior links back inside the
// root are rejected; path substitution cannot redirect an already open fd.
func dirAt(root *os.File, rel string, create bool) (*os.File, error) {
	return walkDir(root, rel, create, false)
}

func checkDirectory(d *os.File) error {
	fi, err := d.Stat()
	if err != nil {
		return err
	}
	if fi.Mode().Perm()&0022 != 0 {
		return errors.New("group- or other-writable profile source/storage directory")
	}
	return nil
}

func walkDir(root *os.File, rel string, create, checkMode bool) (*os.File, error) {
	d, err := openAt(root, ".", syscall.O_DIRECTORY)
	if err != nil {
		return nil, err
	}
	if checkMode {
		if err := checkDirectory(d); err != nil {
			d.Close()
			return nil, err
		}
	}
	if rel == "." || rel == "" {
		return d, nil
	}
	for _, comp := range strings.Split(rel, "/") {
		if comp == "" || comp == "." || comp == ".." {
			d.Close()
			return nil, errors.New("ambiguous directory path")
		}
		next, err := openAt(d, comp, syscall.O_DIRECTORY)
		if create && errors.Is(err, os.ErrNotExist) {
			err = syscall.Mkdirat(int(d.Fd()), comp, 0700)
			if err == nil {
				err = d.Sync()
			} else if errors.Is(err, os.ErrExist) {
				err = nil
			}
			if err == nil {
				next, err = openAt(d, comp, syscall.O_DIRECTORY)
			}
		}
		d.Close()
		if err != nil {
			return nil, err
		}
		if checkMode {
			if err := checkDirectory(next); err != nil {
				next.Close()
				return nil, err
			}
		}
		d = next
	}
	return d, nil
}

func absDir(dir string) (*os.File, error) {
	abs, err := filepath.Abs(dir)
	if err != nil {
		return nil, err
	}
	root, err := os.Open("/")
	if err != nil {
		return nil, err
	}
	defer root.Close()
	return dirAt(root, strings.TrimPrefix(abs, "/"), false)
}

func bounded(src io.Reader, max int64) ([]byte, error) {
	b, err := io.ReadAll(io.LimitReader(src, max+1))
	if err == nil && int64(len(b)) > max {
		return nil, errors.New("profile input exceeds size limit")
	}
	return b, err
}

// Inspect via O_PATH before opening for I/O: even a device or FIFO substituted
// just before the lookup must never be opened for reading.
func readFile(dir *os.File, rel string, max int64) ([]byte, error) {
	return readRestricted(dir, rel, max, false)
}

func readRestricted(dir *os.File, rel string, max int64, ownerOnly bool) ([]byte, error) {
	p, err := walkDir(dir, filepath.Dir(rel), false, true)
	if err != nil {
		return nil, err
	}
	defer p.Close()
	const oPath = 0x200000 // Linux O_PATH
	h, err := openAt(p, filepath.Base(rel), oPath)
	if err != nil {
		return nil, err
	}
	defer h.Close()
	var before, after syscall.Stat_t
	if err := syscall.Fstat(int(h.Fd()), &before); err != nil {
		return nil, err
	}
	if before.Mode&syscall.S_IFMT != syscall.S_IFREG || before.Nlink != 1 || before.Mode&07133 != 0 || before.Size > max {
		return nil, fmt.Errorf("%s: expected bounded, singly-linked, non-executable regular file without unsafe permissions", rel)
	}
	if ownerOnly && (before.Mode&0077 != 0 || before.Uid != uint32(os.Geteuid())) {
		return nil, errors.New("signing key must be owner-only and owned by the operator")
	}
	f, err := os.Open(fdPath(h))
	if err != nil {
		return nil, err
	}
	defer f.Close()
	b, err := bounded(f, max)
	if err != nil {
		return nil, err
	}
	if err := syscall.Fstat(int(f.Fd()), &after); err != nil {
		return nil, err
	}
	if before.Ctim != after.Ctim || before.Nlink != after.Nlink || int64(len(b)) != before.Size {
		return nil, fmt.Errorf("%s changed during capture", rel)
	}
	return b, nil
}

func writeTemp(dir *os.File, b []byte, perm os.FileMode) (string, error) {
	f, err := os.CreateTemp(fdPath(dir), ".stage-")
	if err != nil {
		return "", err
	}
	n := f.Name()
	_, err = f.Write(b)
	if err == nil {
		err = f.Chmod(perm)
	}
	if err == nil {
		err = f.Sync()
	}
	if e := f.Close(); err == nil {
		err = e
	}
	if err != nil {
		os.Remove(n)
		return "", err
	}
	return n, nil
}

func replaceFile(dir *os.File, leaf string, b []byte, perm os.FileMode) error {
	n, err := writeTemp(dir, b, perm)
	if err != nil {
		return err
	}
	defer os.Remove(n)
	if err := os.Rename(n, at(dir, leaf)); err != nil {
		return err
	}
	return dir.Sync()
}

// Caller holds the registry lock or owns a new unpublished directory.
func immutable(dir *os.File, leaf string, b []byte) error {
	existing, err := readFile(dir, leaf, int64(len(b)))
	if err == nil {
		if !bytes.Equal(existing, b) {
			return fmt.Errorf("corrupt immutable artifact %s", leaf)
		}
		return nil
	}
	if !errors.Is(err, os.ErrNotExist) {
		return err
	}
	return replaceFile(dir, leaf, b, 0400)
}

func lockedDir(root *os.File, rel string) (*os.File, error) {
	d, err := dirAt(root, rel, true)
	if err != nil {
		return nil, err
	}
	if err := syscall.Flock(int(d.Fd()), syscall.LOCK_EX); err != nil {
		d.Close()
		return nil, err
	}
	return d, nil // closing the fd releases the lock
}
