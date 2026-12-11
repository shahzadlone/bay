package policy

import (
	"bay.local/bay/internal/core"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
)

// Forget drops the broker and its host-held grants when a VM identity is
// permanently retired. Stop alone intentionally preserves unexpired grants.
func Forget(root, vm string) error {
	if !core.ValidID(vm) || !filepath.IsAbs(root) {
		return errors.New("invalid retiring VM identity")
	}
	if e := Stop(root, &core.Project{VM: vm}); e != nil {
		return e
	}
	dir := grantsDir(root, vm)
	for _, p := range []string{filepath.Dir(dir), dir} {
		st, e := os.Lstat(p)
		if errors.Is(e, os.ErrNotExist) {
			return nil
		}
		if e != nil {
			return e
		}
		if !st.IsDir() {
			return fmt.Errorf("refusing non-directory authority path %s", p)
		}
	}
	entries, e := os.ReadDir(dir)
	if e != nil {
		return e
	}
	for _, ent := range entries {
		n := ent.Name()
		if !ent.Type().IsRegular() || !strings.HasSuffix(n, ".json") || !core.ValidID(strings.TrimSuffix(n, ".json")) {
			return errors.New("unexpected grant directory contents; refusing recursive deletion")
		}
	}
	for _, ent := range entries {
		if e = os.Remove(filepath.Join(dir, ent.Name())); e != nil {
			return e
		}
	}
	if e = os.Remove(dir); e != nil {
		return e
	}
	return core.SyncDir(filepath.Dir(dir))
}
