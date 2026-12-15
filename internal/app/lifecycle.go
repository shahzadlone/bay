package app

import (
	"bay.local/bay/internal/core"
	"bay.local/bay/internal/msb"
	"bay.local/bay/internal/policy"
	"bay.local/bay/internal/profile"
	"bay.local/bay/internal/workflow"
	"bytes"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"path"
	"path/filepath"
	"strings"
)

type App struct {
	S        *core.Store
	D        *msb.Driver
	In       *os.File
	Out, Err io.Writer
}

const guest = "/usr/local/bin/bay-guest"

type info struct {
	Initialized  bool   `json:"initialized"`
	Live         bool   `json:"live"`
	Pane         string `json:"pane"`
	Cwd          string `json:"cwd"`
	Head         string `json:"head"`
	Conversation string `json:"conversation"`
	Mode         string `json:"mode,omitempty"`
}

type inspectReply struct{ buf bytes.Buffer }

func (b *inspectReply) Write(p []byte) (int, error) {
	if len(p) > 32768-b.buf.Len() {
		return 0, errors.New("guest inspection exceeds 32 KiB")
	}
	return b.buf.Write(p)
}
func (a *App) flags(name string) *flag.FlagSet {
	fs := flag.NewFlagSet(name, flag.ContinueOnError)
	fs.SetOutput(a.Err)
	return fs
}
func validCwd(p string) bool {
	return len(p) <= 4096 && path.Clean(p) == p && (p == "/work/repo" || strings.HasPrefix(p, "/work/repo/")) && strings.IndexFunc(p, func(c rune) bool { return c < 32 || c == 127 }) < 0
}
func (a *App) g(p *core.Project, cmd []string, in io.Reader, out io.Writer) error {
	return a.D.Exec(p.VM, append([]string{guest}, cmd...), in, out, a.Err, false)
}
func (a *App) inspect(p *core.Project) (info, error) {
	var i info
	var b inspectReply
	if e := a.g(p, []string{"inspect"}, nil, &b); e != nil {
		return i, e
	}
	if e := json.Unmarshal(b.buf.Bytes(), &i); e != nil {
		return i, fmt.Errorf("guest inspection: %w", e)
	}
	if len(i.Conversation) > 128 || strings.IndexFunc(i.Conversation, func(c rune) bool {
		return !(c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9' || c == '-' || c == '_')
	}) >= 0 {
		return info{}, errors.New("unexpected native conversation identifier")
	}
	return i, nil
}
func (a *App) checkOwner(p *core.Project) error {
	if _, e := os.Lstat(a.swapPath(p)); e == nil {
		return fmt.Errorf("network replacement pending: bay repair %s", p.ID)
	} else if !errors.Is(e, os.ErrNotExist) {
		return e
	}
	switch p.Phase {
	case "retired", "retiring", "importing", "failed", "creating":
		return fmt.Errorf("project %s is %s; refusing automatic launch (bay doctor %s)", p.ID, p.Phase, p.ID)
	}
	return workflow.CheckWorker(a.S, p)
}
func (a *App) state(p *core.Project) (string, error) {
	v, e := a.D.State(p.VM)
	if e == nil && v == "missing" {
		return v, fmt.Errorf("registered project %s is missing backend %s; restore from a backup, not a fresh clone", p.ID, p.VM)
	}
	return v, e
}
func (a *App) grant(p *core.Project) ([]string, error) {
	args, e := policy.VMArgs(a.S.Root, p)
	if e == nil && p.Network == "balanced" {
		e = policy.Start(a.S.Root, p)
	}
	return args, e
}
func (a *App) relay(p *core.Project) error {
	if p.Network != "balanced" {
		return nil
	}
	return a.D.Detach(p.VM, []string{guest, "relay"})
}
func (a *App) phase(p *core.Project, value string) error { p.Phase = value; return a.S.Save(p) }
func (a *App) apply(p *core.Project) error {
	if p.Profile == "" {
		return nil
	}
	digest, e := profile.Resolve(a.S.Root, p.Profile)
	if e != nil {
		return e
	}
	r, e := profile.OpenBundle(a.S.Root, digest)
	if e != nil {
		return e
	}
	defer r.Close()
	if e = a.g(p, []string{"profile-apply", digest}, r, a.Err); e != nil {
		return fmt.Errorf("applying profile %s: %w (private data preserved; use exec --no-refresh for repair)", digest, e)
	}
	if digest == p.Applied {
		return nil
	} // validated in the guest, no host write needed
	p.Applied = digest
	return a.S.Save(p)
}
func (a *App) boot(p *core.Project, skipProfile bool) error {
	if e := a.checkOwner(p); e != nil {
		return e
	}
	state, e := a.state(p)
	if e != nil {
		return e
	}
	if p.Phase == "stopping" {
		return errors.New("interrupted stop: finish with bay stop before reopening")
	}
	if state == "running" && p.Phase == "maintenance" {
		if skipProfile {
			return nil
		}
		return errors.New("profile verification deferred in repair mode; finish repairs with exec --no-refresh, then stop before a normal open")
	}
	if state == "running" && p.Phase == "running" {
		return nil
	}
	if state != "stopped" && !(state == "running" && p.Phase == "starting") {
		return fmt.Errorf("manifest %s / runtime %s disagree: stop %s explicitly before reattaching", p.Phase, state, p.ID)
	}
	if e = a.phase(p, "starting"); e != nil {
		return e
	}
	if p.Network == "balanced" {
		if e = policy.Start(a.S.Root, p); e != nil {
			return e
		}
	}
	if state == "stopped" {
		if e = a.D.Start(p.VM); e != nil {
			return errors.Join(e, a.abortLaunch(p, "stopped", false))
		}
	}
	if !skipProfile {
		e = a.apply(p)
	}
	if e == nil {
		e = a.relay(p)
	}
	if e != nil {
		return errors.Join(e, a.abortLaunch(p, "stopped", false))
	}
	if skipProfile && p.Profile != "" {
		return a.phase(p, "maintenance")
	}
	return a.phase(p, "running")
}

// abortLaunch never claims that an ambiguous or still-running VM is safely stopped.
func (a *App) abortLaunch(p *core.Project, phase string, missingOK bool) error {
	broker := policy.Stop(a.S.Root, p)
	st, e := a.D.State(p.VM)
	if e == nil && st == "running" {
		if e = a.D.Stop(p.VM); e == nil {
			st, e = a.D.State(p.VM)
		}
	}
	if e != nil {
		return errors.Join(broker, fmt.Errorf("failed to verify shutdown; inspect bay doctor %s: %w", p.ID, e))
	}
	if st != "stopped" && !(missingOK && st == "missing") {
		return errors.Join(broker, fmt.Errorf("shutdown not confirmed: %s", st))
	}
	return errors.Join(broker, a.phase(p, phase))
}
func (a *App) stop(p *core.Project) (err error) {
	defer func() {
		if err != nil && p.Phase == "stopping" {
			err = fmt.Errorf("shutdown incomplete; retry bay stop %s: %w", p.ID, err)
		}
	}()
	if p.Phase == "creating" || p.Phase == "failed" {
		return a.abortLaunch(p, "failed", true)
	}
	if p.Phase == "retired" || p.Phase == "retiring" || p.Phase == "importing" {
		return fmt.Errorf("cannot normal-stop %s; phase %s", p.ID, p.Phase)
	}
	state, e := a.state(p)
	if e != nil {
		return e
	}
	if state == "stopped" {
		if e = policy.Stop(a.S.Root, p); e != nil {
			return e
		}
		return a.phase(p, "stopped")
	}
	if state != "running" {
		return fmt.Errorf("cannot stop from %s", state)
	}
	if e = a.phase(p, "stopping"); e != nil {
		return e
	}
	if e = policy.Stop(a.S.Root, p); e != nil {
		return e
	}
	i, e := a.inspect(p)
	if e != nil {
		return e
	}
	capture(p, i)
	if i.Live && validCwd(i.Cwd) {
		p.Cwd = i.Cwd
	}
	if e = a.g(p, []string{"quiesce"}, nil, a.Err); e != nil {
		return e
	}
	if i, e = a.inspect(p); e != nil {
		return e
	}
	capture(p, i)
	if e = a.S.Save(p); e != nil {
		return e
	}
	a.rememberGit(p)
	if e = a.D.Stop(p.VM); e != nil {
		return e
	}
	return a.phase(p, "stopped")
}
func (a *App) configure(p *core.Project) error {
	kind := p.EntryKind
	args := p.Entry
	if kind == "" {
		if len(args) > 0 {
			kind = "exec"
		} else {
			kind = "none"
		}
	}
	cwd := p.Cwd
	if cwd == "" {
		cwd = "/work/repo"
	}
	cfg := map[string]any{"mode": kind, "argv": args, "cwd": cwd}
	if nativeKind(kind) && p.Conversation != "" {
		cfg["conversation"] = p.Conversation
	}
	data, e := json.Marshal(cfg)
	if e != nil {
		return e
	}
	return a.g(p, []string{"configure"}, bytes.NewReader(data), a.Err)
}
func entry(preset string, args []string) (string, []string, error) {
	switch preset {
	case "none":
		if len(args) > 0 {
			return "", nil, errors.New("none takes no arguments")
		}
		return "none", nil, nil
	case "shell":
		if len(args) == 0 {
			args = []string{"/bin/sh"}
		}
		return "shell", args, nil
	case "omp", "pi":
		return preset, append([]string{preset}, args...), nil
	case "codex", "claude":
		return "exec", append([]string{preset}, args...), nil
	case "exec":
		if len(args) == 0 || args[0] == "" {
			return "", nil, errors.New("exec requires an explicit argv after --")
		}
		return "exec", args, nil
	default:
		return "", nil, fmt.Errorf("unknown entry preset %q", preset)
	}
}
func splitArgs(argv []string) ([]string, []string) {
	for i, v := range argv {
		if v == "--" {
			return argv[:i], argv[i+1:]
		}
	}
	return argv, nil
}
func (a *App) enroll(args []string) error {
	opts, argv := splitArgs(args)
	fs := a.flags("enroll")
	var p core.Project
	var source, preset, expected, recipe string
	fs.StringVar(&p.Image, "image", "", "SHA256 of registered image archive")
	fs.StringVar(&p.Binding, "bind", "", "optional host folder shortcut, never mounted")
	fs.StringVar(&source, "repo", "", "HTTPS URL or absolute Git bundle; omit for an empty repo")
	fs.StringVar(&expected, "commit", "", "require exact source HEAD")
	fs.StringVar(&p.Profile, "profile", "", "profile digest or @channel")
	fs.StringVar(&p.Network, "network", "off", "off, balanced, open")
	fs.IntVar(&p.Memory, "memory", 768, "MiB")
	fs.IntVar(&p.CPUs, "cpus", 1, "vCPUs")
	fs.StringVar(&preset, "entry", "shell", "shell, omp, pi, claude, codex, exec, none")
	fs.StringVar(&p.Cwd, "cwd", "/work/repo", "initial guest working directory")
	fs.IntVar(&p.DiskGiB, "disk-gib", 2, "immutable private root disk size: 2, 4 or 8 GiB")
	fs.StringVar(&recipe, "recipe", "", "operator-selected JSON recipe")
	if e := fs.Parse(opts); e != nil {
		return e
	}
	if fs.NArg() != 1 {
		return errors.New("usage: bay enroll [options] ID [-- guest args...]")
	}
	if recipe != "" {
		if e := applyRecipe(fs, recipe, &p, &source, &preset, &argv, &expected); e != nil {
			return e
		}
	}
	if !core.ValidDiskGiB(p.DiskGiB) {
		return errors.New("disk-gib must be 2, 4 or 8")
	}
	p.ID = fs.Arg(0)
	if !core.ValidID(p.ID) || !validCwd(p.Cwd) {
		return errors.New("expected a lowercase project ID and an absolute guest cwd under /work/repo")
	}
	var e error
	p.EntryKind, p.Entry, e = entry(preset, argv)
	if e != nil {
		return e
	}
	p.Version = core.Schema
	p.Owner = a.S.Owner()
	p.Generation = 1
	p.Phase = "creating"
	p.VM, e = core.NewVM()
	if e != nil {
		return e
	}
	if p.Binding != "" {
		p.Binding, e = core.CanonicalDir(p.Binding)
		if e != nil {
			return e
		}
	}
	if e = core.Validate(&p); e != nil {
		return e
	}
	if _, e = os.Stat(filepath.Join(a.S.Root, "images", p.Image+".tar")); e != nil {
		return fmt.Errorf("image is unavailable (bay image add): %w", e)
	}
	if p.Profile != "" {
		if _, e = profile.Resolve(a.S.Root, p.Profile); e != nil {
			return e
		}
	}
	tmp, e := os.MkdirTemp(a.S.Root, ".enroll-*")
	if e != nil {
		return e
	}
	defer os.RemoveAll(tmp)
	bundle, rev, remote, e := seed(tmp, source, expected)
	if e != nil {
		return e
	}
	p.Repo = remote
	p.Revision = rev
	catalog, e := a.S.CatalogLock()
	if e != nil {
		return e
	}
	lock, e := a.S.Lock(p.ID)
	if e != nil {
		catalog()
		return e
	}
	defer lock()
	e = func() error {
		defer catalog()
		if _, e := a.S.Load(p.ID); !errors.Is(e, os.ErrNotExist) {
			if e != nil {
				return e
			}
			return fmt.Errorf("project %s already registered", p.ID)
		}
		if e := a.bindingFree(p.ID, p.Binding); e != nil {
			return e
		}
		return a.S.Save(&p)
	}()
	if e != nil {
		return e
	}
	e = func() error {
		if e := a.D.LoadImage(p.Image); e != nil {
			return e
		}
		args, e := a.grant(&p)
		if e != nil {
			return e
		}
		if e = a.D.Create(&p, args); e != nil {
			return e
		}
		f, e := os.Open(bundle)
		if e != nil {
			return e
		}
		defer f.Close()
		init := []string{"init"}
		if remote != "" {
			init = append(init, remote)
		}
		if e = a.g(&p, init, f, a.Err); e != nil {
			return e
		}
		receipt, e := a.inspect(&p)
		if e != nil {
			return e
		}
		if !receipt.Initialized || receipt.Head != rev {
			return fmt.Errorf("guest checkout not verified: expected %s, observed %s", rev, receipt.Head)
		}
		if e = a.apply(&p); e != nil {
			return e
		}
		a.rememberGit(&p)
		if e = a.D.Stop(p.VM); e != nil {
			return e
		}
		if e = policy.Stop(a.S.Root, &p); e != nil {
			return e
		}
		return a.phase(&p, "stopped")
	}()
	if e != nil {
		return errors.Join(e, a.abortLaunch(&p, "failed", true))
	}
	fmt.Fprintln(a.Out, p.ID)
	return nil
}
func (a *App) bindingFree(id, bind string) error {
	if bind == "" {
		return nil
	}
	all, e := a.S.List()
	if e != nil {
		return e
	}
	for _, p := range all {
		if p.ID != id && p.Binding == bind && p.Phase != "retired" {
			return fmt.Errorf("folder already bound to %s", p.ID)
		}
	}
	return nil
}
