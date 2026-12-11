package sessionmap

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"syscall"
	"time"
	"unicode/utf8"
)

func validBindingText(cwd string, argv []string) bool {
	if !utf8.ValidString(cwd) {
		return false
	}
	for _, s := range argv {
		if !utf8.ValidString(s) {
			return false
		}
	}
	return true
}
func bayPath() (string, error) {
	p := os.Getenv("SESSION_MAP_BAY")
	var err error
	if p == "" {
		p, err = exec.LookPath("bay")
		if err != nil {
			return "", err
		}
	}
	if !filepath.IsAbs(p) {
		return "", errors.New("Bay executable must have a trusted, absolute path")
	}
	return p, nil
}
func launch(e entry, b map[string]binding) error {
	switch e.Kind {
	case "bay":
		p, err := bayPath()
		if err != nil {
			return err
		}
		return syscall.Exec(p, []string{p, "open", "--id", e.Bay}, os.Environ())
	case "local":
		v := b[e.ID]
		if !v.local() {
			return fmt.Errorf("no machine-local binding for %q", e.Name)
		}
		if err := os.Chdir(v.Dir); err != nil {
			return err
		}
		fmt.Fprintf(os.Stderr, "LOCAL UNCONFINED: %q in %q\n", v.Argv[0], v.Dir)
		env := os.Environ()
		for i, s := range env {
			if strings.HasPrefix(s, "PWD=") {
				env[i] = "PWD=" + v.Dir
				break
			}
		}
		return syscall.Exec(v.Argv[0], v.Argv, env)
	default:
		return errors.New("groups cannot be launched")
	}
}

type cappedOutput struct{ buf bytes.Buffer }

func (w *cappedOutput) Write(p []byte) (int, error) {
	if len(p) > maxBytes-w.buf.Len() {
		return 0, errors.New("Bay status output too large")
	}
	return w.buf.Write(p)
}
func bayJSON(dst any, args ...string) error {
	p, err := bayPath()
	if err != nil {
		return err
	}
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, p, args...)
	cmd.WaitDelay = 200 * time.Millisecond
	var buf cappedOutput
	cmd.Stdout = &buf
	if err = cmd.Run(); err != nil {
		return err
	}
	return json.Unmarshal(buf.buf.Bytes(), dst)
}

func bayPhases() (map[string]string, error) {
	var list []struct {
		ID    string `json:"id"`
		Phase string `json:"phase"`
	}
	if err := bayJSON(&list, "list", "--json"); err != nil {
		return nil, err
	}
	if list == nil {
		return nil, errors.New("invalid Bay list response")
	}
	phases := make(map[string]string, len(list))
	for _, row := range list {
		if !slug.MatchString(row.ID) || len(row.Phase) > 32 || !cleanName(row.Phase) {
			return nil, errors.New("invalid Bay status fields")
		}
		if _, ok := phases[row.ID]; ok {
			return nil, errors.New("duplicate Bay ID in status response")
		}
		phases[row.ID] = row.Phase
	}
	return phases, nil
}
