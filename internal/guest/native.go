package guest

import (
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"syscall"
	"time"
)

func native(mode string) bool { return mode == "omp" || mode == "pi" }
func crumb(tty string) (string, error) {
	tail, ok := strings.CutPrefix(tty, "/dev/pts/")
	if !ok || tail == "" || strings.Trim(tail, "0123456789") != "" {
		return "", errors.New("invalid native terminal identity")
	}
	return home + "/.omp/agent/terminal-sessions/pts-" + tail, nil
}
func readSmall(path string) (string, error) {
	f, e := os.Open(path)
	if os.IsNotExist(e) {
		return "", nil
	}
	if e != nil {
		return "", e
	}
	defer f.Close()
	st, e := f.Stat()
	if e != nil {
		return "", e
	}
	if !st.Mode().IsRegular() {
		return "", errors.New("expected native metadata file")
	}
	b, e := io.ReadAll(io.LimitReader(f, 8193))
	if e != nil {
		return "", e
	}
	if len(b) > 8192 {
		return "", errors.New("native metadata too large")
	}
	return string(b), nil
}
func activeID(mode string) (string, error) {
	path := stateDir + "/pi-active"
	if mode == "omp" {
		tty, e := output(tm("display-message", "-p", "-t", "=bay:", "#{pane_tty}"))
		if e != nil {
			return "", e
		}
		path, e = crumb(tty)
		if e != nil {
			return "", e
		}
	}
	v, e := readSmall(path)
	if e != nil || v == "" {
		return "", e
	}
	id := strings.TrimSpace(v)
	if mode == "omp" {
		lines := strings.Split(v, "\n")
		if len(lines) < 2 || !strings.HasPrefix(lines[1], home+"/.omp/agent/sessions/") {
			return "", errors.New("invalid native session breadcrumb")
		}
		base := strings.TrimSuffix(filepath.Base(lines[1]), ".jsonl")
		i := strings.LastIndexByte(base, '_')
		if i < 0 {
			return "", errors.New("noncanonical native transcript path")
		}
		id = base[i+1:]
	}
	if !uuid.MatchString(id) {
		return "", errors.New("invalid native session identifier")
	}
	return id, nil
}
func prepareNative(mode string) error {
	p := stateDir + "/pi-active"
	if mode == "omp" {
		tty, e := os.Readlink("/proc/self/fd/0")
		if e != nil {
			return e
		}
		p, e = crumb(tty)
		if e != nil {
			return e
		}
	}
	if e := os.Remove(p); e != nil && !os.IsNotExist(e) {
		return e
	}
	return nil
}
func stopNative(id string) error {
	pidstr, e := output(tm("display-message", "-p", "-t", "=bay:", "#{pane_pid}"))
	if e != nil {
		return e
	}
	pid, e := strconv.Atoi(pidstr)
	if e != nil || pid <= 1 {
		return errors.New("invalid pane process")
	}
	p, e := os.FindProcess(pid)
	if e != nil {
		return e
	}
	defer p.Release()
	if e = p.Signal(syscall.SIGTERM); e != nil && !errors.Is(e, os.ErrProcessDone) {
		return e
	}
	deadline := time.Now().Add(10 * time.Second)
	for time.Now().Before(deadline) {
		current, _, e := pane()
		if e != nil {
			return e
		}
		if current != id {
			return nil
		}
		time.Sleep(25 * time.Millisecond)
	}
	return fmt.Errorf("native pane %s did not finish graceful shutdown", id)
}
