package sessionmap

import (
	"bytes"
	"context"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strings"
	"syscall"
	"testing"
	"time"
	"unsafe"
)

// The status/route recorder checks the public CLI boundary; no VM runtime
// is embedded in, or needed by, the picker. Local launches exec real programs.
func TestMain(m *testing.M) {
	if os.Getenv("SESSION_MAP_PANE_TEST") == "run" {
		if filepath.Base(os.Args[0]) == "bay-contract-recorder" {
			switch {
			case slices.Equal(os.Args[1:], []string{"list", "--json"}):
				fmt.Println(`[{"version":1,"id":"api","phase":"stopped"},{"version":1,"id":"gap","phase":"failed"}]`)
			case slices.Equal(os.Args[1:], []string{"doctor"}):
				fmt.Println(`{"version":1,"missing":["gap"]}`)
			case slices.Equal(os.Args[1:], []string{"open", "--id", "fresh"}):
				fmt.Println("received: open --id fresh")
			case slices.Equal(os.Args[1:], []string{"enroll", "--recipe", "/proc/self/fd/3", "--repo", recipeRepo, "fresh"}):
				// Swap the original after validation and before reading the passed file.
				if err := os.WriteFile(filepath.Join(filepath.Dir(os.Args[0]), "reviewed.json"), []byte("substituted recipe"), 0600); err != nil {
					os.Exit(2)
				}
				raw, err := os.ReadFile(os.Args[3])
				if err != nil {
					fmt.Fprintln(os.Stderr, err)
					os.Exit(2)
				}
				fmt.Println("fresh:" + pin(string(raw)))
			case slices.Equal(os.Args[1:], []string{"open", "--id", "api"}):
				fmt.Println("received: open --id api")
			default:
				fmt.Fprintln(os.Stderr, "unexpected Bay argv:", os.Args[1:])
				os.Exit(1)
			}
			os.Exit(0)
		}
		if err := Run(os.Args[1:]); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		os.Exit(0)
	}
	os.Exit(m.Run())
}

type pane struct {
	master, slave *os.File
	original      syscall.Termios
	cmd           *exec.Cmd
	pending       string
}

func startPane(t *testing.T, s store, bay string) *pane {
	t.Helper()
	m, err := os.OpenFile("/dev/ptmx", os.O_RDWR|syscall.O_NOCTTY, 0)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { m.Close() })
	var lock int32
	if err = ioctl(m.Fd(), syscall.TIOCSPTLCK, unsafe.Pointer(&lock)); err != nil {
		t.Fatal(err)
	}
	var n uint32
	if err = ioctl(m.Fd(), syscall.TIOCGPTN, unsafe.Pointer(&n)); err != nil {
		t.Fatal(err)
	}
	sl, err := os.OpenFile(fmt.Sprintf("/dev/pts/%d", n), os.O_RDWR|syscall.O_NOCTTY, 0)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { sl.Close() })
	p := &pane{master: m, slave: sl}
	p.resize(t, 16, 100)
	if err = ioctl(sl.Fd(), syscall.TCGETS, unsafe.Pointer(&p.original)); err != nil {
		t.Fatal(err)
	}
	exe, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 12*time.Second)
	p.cmd = exec.CommandContext(ctx, exe, "--map", s.path)
	p.cmd.Dir = t.TempDir()
	p.cmd.Env = []string{"PATH=/no-programs", "HOME=" + p.cmd.Dir, "SESSION_MAP_PANE_TEST=run", "SESSION_MAP_BAY=" + bay, "XDG_STATE_HOME=" + filepath.Dir(s.private), "TERM=xterm-256color"}
	p.cmd.Stdin = sl
	p.cmd.Stdout = sl
	p.cmd.Stderr = sl
	p.cmd.SysProcAttr = &syscall.SysProcAttr{Setsid: true, Setctty: true, Ctty: 0}
	if err = p.cmd.Start(); err != nil {
		cancel()
		t.Fatal(err)
	}
	t.Cleanup(func() {
		cancel()
		if p.cmd.ProcessState == nil {
			p.cmd.Wait()
		}
	})
	return p
}
func (p *pane) resize(t *testing.T, h, w uint16) {
	t.Helper()
	sz := screenSize{rows: h, cols: w}
	if err := ioctl(p.master.Fd(), syscall.TIOCSWINSZ, unsafe.Pointer(&sz)); err != nil {
		t.Fatal(err)
	}
}
func (p *pane) send(t *testing.T, s string) {
	t.Helper()
	if _, err := p.master.WriteString(s); err != nil {
		t.Fatal(err)
	}
}
func (p *pane) until(t *testing.T, marker string) string {
	t.Helper()
	deadline := time.Now().Add(4 * time.Second)
	var b bytes.Buffer
	b.WriteString(p.pending)
	p.pending = ""
	for {
		if i := strings.Index(b.String(), marker); i >= 0 {
			end := i + len(marker)
			p.pending = b.String()[end:]
			return b.String()[:end]
		}
		if time.Now().After(deadline) {
			t.Fatalf("waiting for %q, pane showed %q", marker, b.String())
		}
		ready, err := pollInput(p.master.Fd(), 100)
		if err == syscall.EINTR {
			continue
		}
		if err != nil {
			t.Fatal(err)
		}
		if !ready {
			continue
		}
		var data [8192]byte
		n, err := p.master.Read(data[:])
		if err != nil {
			t.Fatal(err)
		}
		b.Write(data[:n])
	}
}
func (p *pane) finish(t *testing.T) {
	t.Helper()
	if err := p.cmd.Wait(); err != nil {
		t.Fatal(err)
	}
	var state syscall.Termios
	if err := ioctl(p.slave.Fd(), syscall.TCGETS, unsafe.Pointer(&state)); err != nil {
		t.Fatal(err)
	}
	if state != p.original {
		t.Fatal("terminal flags not restored after picker exit")
	}
}
func TestLocalPaneNavigationResizeAndHandoff(t *testing.T) {
	s := sandbox(t)
	root := run(t, s, "add", "group", "Work")
	tools := run(t, s, "add", "--parent", root, "group", "Tools")
	local := run(t, s, "add", "local", "Operator")
	run(t, s, "reparent", local, tools)
	dir := t.TempDir()
	literal := "$(touch SHOULD_NOT_EXIST); spaced *"
	run(t, s, "bind", local, dir, "--", "/bin/sh", "-c", `printf 'bound-cwd=%s\narg=<%s>\n' "$(pwd -P)" "$1"`, "test", literal)
	p := startPane(t, s, "")
	p.until(t, "\x1b[?1049h")
	p.until(t, "[+] Work")
	p.send(t, "\x1b[C")
	p.until(t, "[+] Tools")
	p.send(t, "\x1b[B\x1bOC")
	p.until(t, "[LOCAL UNCONFINED] Operator")
	p.send(t, "\x1b[D")
	p.until(t, "[+] Tools")
	p.send(t, "/oper\r")
	p.until(t, "Session Map   /oper")
	p.send(t, "\x1b[200~\r\rq\x1b[201~\x1b[B\x1b[B")
	p.until(t, "ID "+local)
	p.resize(t, 3, 20)
	p.until(t, "Resize terminal")
	p.resize(t, 11, 90)
	p.until(t, "\x1b[11;1H")
	p.send(t, "\r")
	p.until(t, "UNCONFINED LOCAL LAUNCH")
	p.send(t, "\x1b")
	p.until(t, "Session Map   /oper")
	p.send(t, "\r\r")
	p.until(t, "\x1b[?2004l\x1b[?25h\x1b[?1049l")
	p.until(t, "bound-cwd="+dir)
	p.until(t, "arg=<"+literal+">")
	p.finish(t)
	if _, err := os.Stat(filepath.Join(dir, "SHOULD_NOT_EXIST")); !os.IsNotExist(err) {
		t.Fatalf("shell evaluation detected: %v", err)
	}
}
func TestBayPaneStatusAndStableRoute(t *testing.T) {
	s := sandbox(t)
	g := run(t, s, "add", "group", "Fleet")
	id := run(t, s, "add", "bay", "Old", "api")
	run(t, s, "rename", id, "Production")
	run(t, s, "reparent", id, g)
	exe, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(t.TempDir(), "bay-contract-recorder")
	if err = os.Symlink(exe, path); err != nil {
		t.Fatal(err)
	}
	p := startPane(t, s, path)
	p.until(t, "[+] Fleet")
	p.send(t, "\x1b[C")
	p.until(t, "[BAY api · stopped] Production")
	p.send(t, "\x1b[B\r")
	p.until(t, "\x1b[?1049l")
	p.until(t, "received: open --id api")
	p.finish(t)
}

func TestCancelRestoresPaneWithoutOpening(t *testing.T) {
	s := sandbox(t)
	id := run(t, s, "add", "local", "Unbound")
	p := startPane(t, s, "")
	p.until(t, "ID "+id)
	p.send(t, "\r")
	p.until(t, "No local authorization")
	p.send(t, "\x03")
	p.until(t, "\x1b[?1049l")
	p.finish(t)
}
