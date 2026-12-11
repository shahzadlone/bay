package app

import (
	"bay.local/bay/internal/core"
	"crypto/rand"
	"errors"
	"os"
	"path/filepath"
	"strings"
)

func newKey(root, name string) error {
	p, e := filepath.Abs(name)
	if e != nil {
		return e
	}
	dir, e := filepath.EvalSymlinks(filepath.Dir(p))
	if e != nil {
		return e
	}
	if dir == root || strings.HasPrefix(dir, root+"/") {
		return errors.New("store recovery key separately from BAY_HOME")
	}
	st, e := os.Stat(dir)
	if e != nil {
		return e
	}
	if st.Mode().Perm()&0077 != 0 {
		return errors.New("recovery key parent directory must be private (0700)")
	}
	full := filepath.Join(dir, filepath.Base(p))
	f, e := os.OpenFile(full, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0600)
	if e != nil {
		return e
	}
	ok := false
	defer func() {
		f.Close()
		if !ok {
			os.Remove(full)
		}
	}()
	key := make([]byte, 32)
	defer clear(key)
	if _, e = rand.Read(key); e != nil {
		return e
	}
	if _, e = f.Write(key); e != nil {
		return e
	}
	if e = f.Sync(); e != nil {
		return e
	}
	if e = f.Close(); e != nil {
		return e
	}
	if e = core.SyncDir(dir); e != nil {
		return e
	}
	ok = true
	return nil
}
