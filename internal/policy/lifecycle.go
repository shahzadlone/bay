package policy

import (
	"crypto/sha256"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"strconv"
	"syscall"
	"time"

	"bay.local/bay/internal/core"
)

const relayPort = 48891

// Native @dns is Host:53. Only use it for name-policy evaluation (which skips CIDRs).
// Literal IPv4/IPv6 traffic, including direct DNS to an interface of the host, must
// match public or be denied before this rule. The gateway uses the configured resolver.
const openRules = "deny:egress@0.0.0.0/8,deny:egress@240.0.0.0/4,deny:egress@168.63.129.16,allow:egress@public,deny:egress@0.0.0.0/0,deny:egress@[::/0],allow:egress@dns"

func socketDir(root, vm string) string {
	h := sha256.Sum256([]byte(filepath.Clean(root) + "\x00" + vm))
	return fmt.Sprintf("/tmp/bay-net-%d-%x", os.Geteuid(), h[:16])
}
func socketPath(dir string) string { return filepath.Join(dir, "broker.sock") }

// VMArgs is pure and returns the complete network configuration, never additions to an ambient allow rule.
func VMArgs(root string, p *core.Project) ([]string, error) {
	if p == nil || !filepath.IsAbs(root) || !core.ValidID(p.VM) {
		return nil, errors.New("invalid VM policy identity")
	}
	if p.Parent != "" && p.Network != "off" {
		return nil, errors.New("workers must use off")
	}
	switch p.Network {
	case "off":
		return []string{"--no-net"}, nil
	case "balanced":
		return []string{"--no-net", "--vsock", socketPath(socketDir(root, p.VM)) + ":" + strconv.Itoa(relayPort)}, nil
	case "open":
		return []string{"--net-default", "deny", "--net-rule", openRules}, nil
	default:
		return nil, errors.New("unknown network mode")
	}
}
func privateRuntime(dir string, create bool) error {
	if create {
		if e := os.Mkdir(dir, 0700); e != nil && !os.IsExist(e) {
			return e
		}
	}
	fi, e := os.Lstat(dir)
	if e != nil {
		return e
	}
	if !fi.IsDir() || fi.Mode().Perm() != 0700 || int(fi.Sys().(*syscall.Stat_t).Uid) != os.Geteuid() {
		return errors.New("unsafe broker runtime directory")
	}
	return nil
}
func life(dir string) (*os.File, error) {
	return os.OpenFile(filepath.Join(dir, "life"), os.O_CREATE|os.O_RDWR, 0600)
}

// Start and Stop are serialized by the caller's project lock. The inherited flock is a lifetime proof, not a PID file.
func Start(root string, p *core.Project) error {
	if _, e := VMArgs(root, p); e != nil {
		return e
	}
	if p.Network != "balanced" {
		return Stop(root, p)
	}
	dir := socketDir(root, p.VM)
	if e := privateRuntime(dir, true); e != nil {
		return e
	}
	l, e := life(dir)
	if e != nil {
		return e
	}
	defer l.Close()
	e = syscall.Flock(int(l.Fd()), syscall.LOCK_EX|syscall.LOCK_NB)
	if errors.Is(e, syscall.EWOULDBLOCK) {
		c, e := net.DialTimeout("unix", socketPath(dir), time.Second)
		if e != nil {
			return errors.New("broker is busy or unavailable; stop and reopen")
		}
		return c.Close()
	}
	if e != nil {
		return e
	}
	if e = core.AtomicWrite(filepath.Join(dir, "enabled"), []byte("1"), 0600); e != nil {
		return e
	}
	r, w, e := os.Pipe()
	if e != nil {
		return e
	}
	defer r.Close()
	defer w.Close()
	cmd := exec.Command("/proc/self/exe", "policy", "_serve", p.ID, p.VM)
	cmd.Env = []string{"BAY_HOME=" + root}
	cmd.Dir = "/"
	cmd.SysProcAttr = &syscall.SysProcAttr{Setsid: true}
	cmd.ExtraFiles = []*os.File{l, w}
	if e = cmd.Start(); e != nil {
		return e
	}
	w.Close()
	r.SetReadDeadline(time.Now().Add(8 * time.Second))
	var signal [1]byte
	_, e = io.ReadFull(r, signal[:])
	if e != nil || signal[0] != 1 {
		cmd.Process.Kill()
		cmd.Wait()
		return errors.New("broker did not bind its private socket")
	}
	go cmd.Wait()
	return nil
}

// Stop denies new requests and waits until the broker process has closed existing streams.
func Stop(root string, p *core.Project) error {
	if p == nil || !core.ValidID(p.VM) {
		return errors.New("invalid VM identity")
	}
	dir := socketDir(root, p.VM)
	if e := privateRuntime(dir, false); os.IsNotExist(e) {
		return nil
	} else if e != nil {
		return e
	}
	if e := os.Remove(filepath.Join(dir, "enabled")); e != nil && !os.IsNotExist(e) {
		return e
	}
	l, e := life(dir)
	if e != nil {
		return e
	}
	defer l.Close()
	if e = syscall.Flock(int(l.Fd()), syscall.LOCK_EX); e != nil {
		return e
	}
	return os.RemoveAll(dir)
}
func serveChild(root string, args []string) error {
	if len(args) != 2 || !core.ValidID(args[0]) || !core.ValidID(args[1]) {
		return errors.New("internal broker invocation")
	}
	dir := socketDir(root, args[1])
	if e := privateRuntime(dir, false); e != nil {
		return e
	}
	l := os.NewFile(3, "life")
	ready := os.NewFile(4, "ready")
	if l == nil || ready == nil {
		return errors.New("missing inherited descriptors")
	}
	defer l.Close()
	defer ready.Close()
	li, e := l.Stat()
	if e != nil {
		return e
	}
	di, e := os.Stat(filepath.Join(dir, "life"))
	if e != nil || !os.SameFile(li, di) {
		return errors.New("not a managed broker")
	}
	if e = syscall.Flock(int(l.Fd()), syscall.LOCK_EX|syscall.LOCK_NB); e != nil {
		return e
	}
	active := func() bool { _, err := os.Stat(filepath.Join(dir, "enabled")); return err == nil }
	if !active() {
		return errors.New("broker disabled")
	}
	path := socketPath(dir)
	if e = os.Remove(path); e != nil && !os.IsNotExist(e) {
		return e
	}
	ln, e := net.Listen("unix", path)
	if e != nil {
		return e
	}
	defer ln.Close()
	if e = os.Chmod(path, 0600); e != nil {
		return e
	}
	gate := &drainingHandler{next: broker{directory: grantsDir(root, args[1]), enabled: active, transport: serviceTransport()}}
	defer gate.drain()
	srv := &http.Server{Handler: gate, ErrorLog: log.New(io.Discard, "", 0), ReadHeaderTimeout: 5 * time.Second, IdleTimeout: 15 * time.Second, MaxHeaderBytes: 16384}
	bounded := &limitedListener{Listener: ln, slots: make(chan struct{}, 16), done: make(chan struct{})}
	srv.SetKeepAlivesEnabled(false)
	errc := make(chan error, 1)
	go func() { errc <- srv.Serve(bounded) }()
	if _, e = ready.Write([]byte{1}); e != nil {
		return e
	}
	ready.Close()
	tick := time.NewTicker(80 * time.Millisecond)
	defer tick.Stop()
	for {
		select {
		case e := <-errc:
			return e
		case <-tick.C:
			if !active() {
				return srv.Close()
			}
		}
	}
}
