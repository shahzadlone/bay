package app

import (
	"bay.local/bay/internal/core"
	"bay.local/bay/internal/msb"
	"bay.local/bay/internal/policy"
	"bay.local/bay/internal/profile"
	"bay.local/bay/internal/transfer"
	"bay.local/bay/internal/workflow"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"slices"
)

const Help = `Bay — private durable project VMs (Linux, microsandbox 0.8.4)
  bay                                  attach from a bound folder
  bay -i | --interactive               workspace dashboard with Git status
  bay init | owner | version           initialize/read operator registry
  bay image add [--sha256 HEX] TAR     retain an offline base and print its digest
  bay enroll [--image HEX] [--repo HTTPS_URL|ABS_BUNDLE] [--recipe FILE]
             [--bind DIR] [--entry omp|pi|codex|claude|shell|exec|none]
             [--memory MIB] [--cpus N] [--disk-gib 2|4|8]
             [--profile @CHANNEL|HEX] [--network off|balanced|open] ID [-- argv...]
  bay open [--id ID]                   reattach if live; resume explicitly after cold start
  bay start ID | stop ID               boot/stop without automatic terminal replay
  bay shell ID                         open a separate recovery shell
  bay exec [--tty] [--no-refresh] ID -- program arg...
  bay status [--json] [ID] | list [--json] [--git] | doctor [ID]
  bay capacity ID                      report advisory cold-boot resource preflight as JSON
  bay plan [--json] [ID] | recipe ID   preview next open or export clean rebuild settings
  bay entry [--preset NAME] [--cwd DIR] [--resume-id UUID] ID [-- argv...]
  bay bind ID ABS_FOLDER               bind this host shortcut without mounting it
  bay profile diff|publish|...         review and publish portable config
  bay profile-set ID @CHANNEL|HEX [-- ID...]  queue a pin or channel on explicit projects
  bay profile-refresh ID               apply on cold boot, queue if already live
  bay policy ... | set-network ID off|balanced|open
  bay checkpoint ... | worker ...      approved checkpoints and disposable children
  bay export ... | import ... | move ...  encrypted cold transport and fencing
  bay verify --key KEY ARCHIVE           verify backup bytes without a registry or VM
  bay keygen NEW_PRIVATE_FILE           create a recovery key outside the registry
  bay repair ID | destroy --confirm ID ID
Use BAY_HOME for dedicated private state, BAY_MSB for a pinned local runtime. No host home mounts.
`

func Run(args []string, in *os.File, out, stderr io.Writer) error {
	if len(args) > 0 {
		switch args[0] {
		case "help", "-h", "--help":
			fmt.Fprint(out, Help)
			return nil
		case "verify":
			return transfer.Verify(args[1:], out)
		case "version", "--version":
			fmt.Fprintln(out, "bay 0.1.0")
			return nil
		}
	}
	root, e := core.DefaultRoot()
	if e != nil {
		return e
	}
	if len(args) > 0 && args[0] == "capacity" {
		// A query must not initialize a new registry.
		if _, e := os.Stat(filepath.Join(root, "owner")); e != nil {
			return e
		}
	}
	s, e := core.Open(root)
	if e != nil {
		return e
	}
	a := App{s, &msb.Driver{Root: s.Root}, in, out, stderr}
	return a.run(args)
}
func (a *App) run(args []string) error {
	if len(args) == 0 {
		args = []string{"open"}
	}
	cmd, rest := args[0], args[1:]
	switch cmd {
	case "init", "owner":
		if len(rest) != 0 {
			return errors.New("unexpected arguments")
		}
		fmt.Fprintln(a.Out, a.S.Owner())
		return nil
	case "image":
		if len(rest) == 0 || rest[0] != "add" {
			return errors.New("usage: bay image add [--sha256 HEX] IMAGE.tar")
		}
		fs := a.flags("image add")
		expected := fs.String("sha256", "", "verified archive digest")
		if e := fs.Parse(rest[1:]); e != nil {
			return e
		}
		if fs.NArg() != 1 {
			return errors.New("image archive path required")
		}
		s, e := addImage(a.S, fs.Arg(0), *expected)
		if e == nil {
			fmt.Fprintln(a.Out, s)
		}
		return e
	case "-i", "--interactive":
		return a.interactive(rest)
	case "list":
		fs := a.flags("list")
		asJSON := fs.Bool("json", false, "print project registry JSON")
		withGit := fs.Bool("git", false, "include workspace Git observations in JSON")
		if e := fs.Parse(rest); e != nil {
			return e
		}
		if fs.NArg() != 0 {
			return errors.New("usage: bay list [--json] [--git]")
		}
		if *asJSON && !*withGit {
			// Registry-only readers (including Session Map) never enter guests.
			rows, e := a.S.List()
			if e != nil {
				return e
			}
			return json.NewEncoder(a.Out).Encode(rows)
		}
		rows, e := a.workspaceRows()
		if e != nil {
			return e
		}
		if *asJSON {
			return json.NewEncoder(a.Out).Encode(rows)
		}
		for _, p := range rows {
			fmt.Fprintf(a.Out, "%s\t%s\t%s\t%s\t%s\n", p.ID, p.Phase, p.Network, p.EntryKind, p.Git.String())
		}
		return nil
	case "enroll":
		return a.enroll(rest)
	case "policy":
		return policy.Run(a.S.Root, rest, a.Out)
	case "profile":
		return profile.Run(a.S.Root, rest, a.Out)
	case "export", "import", "move":
		return transfer.Run(a.S, a.D, args, a.Out)
	case "keygen":
		if len(rest) != 1 {
			return errors.New("usage: bay keygen NEW_PRIVATE_KEY_FILE")
		}
		return newKey(a.S.Root, rest[0])
	case "worker", "checkpoint":
		return workflow.Run(a.S, a.D, args, a.Out)
	case "open":
		return a.open(rest)
	case "exec", "shell":
		return a.exec(cmd, rest)
	case "status", "doctor":
		return a.status(cmd, rest)
	case "capacity":
		return a.capacity(rest)
	case "plan", "recipe":
		return a.projectPlan(cmd, rest)
	case "entry":
		return a.setEntry(rest)
	case "destroy":
		return a.destroy(rest)
	case "bind":
		if len(rest) != 2 {
			return errors.New("usage: bay bind ID ABS_FOLDER")
		}
		bind, e := core.CanonicalDir(rest[1])
		if e != nil {
			return e
		}
		unlock, e := a.S.CatalogLock()
		if e != nil {
			return e
		}
		defer unlock()
		return a.with(rest[0], func(p *core.Project) error {
			if e := a.mutable(p); e != nil {
				return e
			}
			if e := a.bindingFree(p.ID, bind); e != nil {
				return e
			}
			p.Binding = bind
			return a.S.Save(p)
		})
	case "set-network":
		if len(rest) != 2 {
			return errors.New("usage: bay set-network ID off|balanced|open")
		}
		return a.with(rest[0], func(p *core.Project) error { return a.setNetwork(p, rest[1]) })
	case "profile-set":
		return a.setProfile(rest)
	case "repair", "start", "stop", "profile-refresh":
		if len(rest) != 1 {
			return fmt.Errorf("usage: bay %s ID", cmd)
		}
		return a.with(rest[0], func(p *core.Project) error {
			switch cmd {
			case "repair":
				return a.repair(p)
			case "stop":
				return a.stop(p)
			case "profile-refresh":
				if e := a.mutable(p); e != nil {
					return e
				}
				st, e := a.state(p)
				if e != nil {
					return e
				}
				if st == "running" {
					fmt.Fprintln(a.Out, "queued for next cold open; live session unchanged")
					return nil
				}
				if e = a.boot(p, false); e != nil {
					return e
				}
				return a.stop(p)
			default:
				return a.boot(p, false)
			}
		})
	default:
		return fmt.Errorf("unknown command %q; see bay help", cmd)
	}
}
func (a *App) setProfile(args []string) error {
	if len(args) != 2 && (len(args) < 4 || args[2] != "--") {
		return errors.New("usage: bay profile-set ID @channel|digest [-- ID...]")
	}
	ref := args[1]
	ids := []string{args[0]}
	if len(args) > 2 {
		ids = append(ids, args[3:]...)
	}
	slices.Sort(ids)
	projects := make([]*core.Project, 0, len(ids))
	for i, id := range ids {
		if i > 0 && ids[i-1] == id {
			return fmt.Errorf("duplicate project ID %q", id)
		}
		unlock, err := a.S.Lock(id)
		if err != nil {
			return err
		}
		defer unlock()
		p, err := a.S.Load(id)
		if err != nil {
			return fmt.Errorf("%s: %w", id, err)
		}
		if err := a.mutable(p); err != nil {
			return fmt.Errorf("%s: %w", id, err)
		}
		if len(ids) > 1 && p.Phase != "running" && p.Phase != "stopped" {
			return fmt.Errorf("%s: cannot bulk-select a profile while %s", id, p.Phase)
		}
		projects = append(projects, p)
	}
	if _, err := profile.Resolve(a.S.Root, ref); err != nil {
		return err
	}
	for i, p := range projects {
		if p.Profile == ref {
			continue
		}
		p.Profile = ref
		if err := a.S.Save(p); err != nil {
			// Save can fail syncing the directory after the rename succeeded.
			return fmt.Errorf("saving %s: %w; confirmed %v, inspect %s, not attempted %v", p.ID, err, ids[:i], p.ID, ids[i+1:])
		}
	}
	if len(ids) == 1 {
		fmt.Fprintln(a.Out, "queued for next cold open")
	} else {
		fmt.Fprintf(a.Out, "queued for next cold open on %d projects\n", len(ids))
	}
	return nil
}

func (a *App) with(id string, fn func(*core.Project) error) error {
	l, e := a.S.Lock(id)
	if e != nil {
		return e
	}
	defer l()
	p, e := a.S.Load(id)
	if e != nil {
		return e
	}
	return fn(p)
}
func (a *App) mutable(p *core.Project) error {
	if e := a.checkOwner(p); e != nil {
		return e
	}
	if p.Parent != "" {
		return errors.New("workers do not inherit or change project authority")
	}
	return nil
}
func (a *App) resolve(id string) (string, error) {
	if id != "" {
		if !core.ValidID(id) {
			return "", errors.New("invalid project ID")
		}
		return id, nil
	}
	cwd, e := os.Getwd()
	if e != nil {
		return "", e
	}
	return a.S.Resolve(cwd)
}
func (a *App) open(args []string) error {
	fs := a.flags("open")
	id := fs.String("id", "", "project ID (or bound cwd)")
	if e := fs.Parse(args); e != nil {
		return e
	}
	if fs.NArg() == 1 && *id == "" {
		*id = fs.Arg(0)
	} else if fs.NArg() != 0 {
		return errors.New("usage: bay open [--id ID]")
	}
	s, e := a.resolve(*id)
	if e != nil {
		return e
	}
	var vm string
	e = a.with(s, func(p *core.Project) error {
		if e := a.boot(p, false); e != nil {
			return e
		}
		vm = p.VM
		i, e := a.inspect(p)
		if e != nil {
			return e
		}
		if i.Live {
			return nil
		} // live guest owns its current native conversation
		if e := a.configure(p); e != nil {
			return e
		}
		return a.g(p, []string{"ensure"}, nil, a.Err)
	})
	if e != nil {
		return e
	}
	return a.D.Exec(vm, []string{guest, "attach"}, a.In, a.Out, a.Err, true)
}
func (a *App) exec(cmd string, args []string) error {
	options, argv := splitArgs(args)
	fs := a.flags(cmd)
	tty := fs.Bool("tty", cmd == "shell", "allocate a guest terminal")
	skip := fs.Bool("no-refresh", cmd == "shell", "defer failed/pending profile changes for recovery")
	if e := fs.Parse(options); e != nil {
		return e
	}
	if fs.NArg() != 1 {
		return fmt.Errorf("usage: bay %s [options] ID [-- argv...]", cmd)
	}
	if cmd == "shell" {
		if len(argv) > 0 {
			return errors.New("shell takes no guest arguments; use exec")
		}
		argv = []string{"/bin/sh", "-l"}
	}
	if len(argv) == 0 {
		return errors.New("exec requires -- program argv...")
	}
	var vm string
	e := a.with(fs.Arg(0), func(p *core.Project) error { vm = p.VM; return a.boot(p, *skip) })
	if e != nil {
		return e
	}
	return a.D.Exec(vm, append([]string{guest, "exec", "--"}, argv...), a.In, a.Out, a.Err, *tty)
}
func (a *App) status(cmd string, args []string) error {
	fs := a.flags(cmd)
	fs.Bool("json", true, "output JSON")
	if e := fs.Parse(args); e != nil {
		return e
	}
	if fs.NArg() > 1 {
		return errors.New("expected at most one ID")
	}
	if cmd == "doctor" && fs.NArg() == 0 {
		states, e := a.D.List()
		if e != nil {
			return e
		}
		all, e := a.S.List()
		if e != nil {
			return e
		}
		var missing, unregistered []string
		owned := map[string]bool{}
		for _, p := range all {
			owned[p.VM] = true
			if _, ok := states[p.VM]; !ok && p.Phase != "retired" {
				missing = append(missing, p.ID)
			}
		}
		for v := range states {
			if !owned[v] {
				unregistered = append(unregistered, v)
			}
		}
		return json.NewEncoder(a.Out).Encode(map[string]any{"version": 1, "owner": a.S.Owner(), "projects": len(all), "backend": states, "missing": missing, "unregistered": unregistered})
	}
	id, e := a.resolve(fs.Arg(0))
	if e != nil {
		return e
	}
	return a.with(id, func(p *core.Project) error {
		st, e := a.D.State(p.VM)
		if e != nil {
			return e
		}
		r := map[string]any{"version": 1, "project": p, "runtime": st}
		r["git"] = a.gitStatus(context.Background(), p, st)
		if p.Profile != "" {
			wanted, e := profile.Resolve(a.S.Root, p.Profile)
			if e != nil {
				r["profile_error"] = e.Error()
			} else {
				r["wanted"] = wanted
				r["update_available"] = wanted != p.Applied
			}
		}
		if st == "running" {
			i, e := a.inspect(p)
			if e != nil {
				r["guest_error"] = e.Error()
			} else {
				r["guest"] = i
			}
		}
		return json.NewEncoder(a.Out).Encode(r)
	})
}
func (a *App) setEntry(args []string) error {
	opts, argv := splitArgs(args)
	fs := a.flags("entry")
	preset := fs.String("preset", "exec", "entry preset")
	cwd := fs.String("cwd", "", "guest working directory")
	resume := fs.String("resume-id", "", "explicit existing native conversation UUID")
	if e := fs.Parse(opts); e != nil {
		return e
	}
	if fs.NArg() != 1 {
		return errors.New("usage: bay entry [--preset NAME] [--cwd DIR] ID [-- argv...]")
	}
	mode, argv, e := entry(*preset, argv)
	if e != nil {
		return e
	}
	return a.with(fs.Arg(0), func(p *core.Project) error {
		if e := a.mutable(p); e != nil {
			return e
		}
		st, e := a.state(p)
		if e != nil {
			return e
		}
		if st != "stopped" {
			return errors.New("stop the project before changing its default entry; no active agent was interrupted")
		}
		if e := chooseEntry(p, mode, argv, *cwd, *resume); e != nil {
			return e
		}
		return a.S.Save(p)
	})
}
func (a *App) destroy(args []string) error {
	fs := a.flags("destroy")
	confirm := fs.String("confirm", "", "exact ID acknowledging loss of guest storage")
	if e := fs.Parse(args); e != nil {
		return e
	}
	if fs.NArg() != 1 || *confirm != fs.Arg(0) {
		return errors.New("destructive: bay destroy --confirm ID ID (make an independent backup first)")
	}
	return a.with(fs.Arg(0), func(p *core.Project) error {
		if p.Parent != "" {
			return errors.New("use worker discard")
		}
		if p.Phase == "importing" || p.Destination != "" {
			return errors.New("cannot destroy an importing or moved project using this operation")
		}
		if p.Phase == "retired" {
			return errors.New("project already retired")
		}
		if _, e := os.Lstat(a.swapPath(p)); e == nil {
			return errors.New("network change incomplete; run bay repair before destroying either disk")
		} else if !errors.Is(e, os.ErrNotExist) {
			return e
		}
		if e := a.phase(p, "retiring"); e != nil {
			return e
		}
		if e := policy.Forget(a.S.Root, p.VM); e != nil {
			return e
		}
		st, e := a.D.State(p.VM)
		if e != nil {
			return e
		}
		if st == "running" {
			if e = a.D.Stop(p.VM); e != nil {
				return e
			}
		}
		if st != "missing" {
			if e = a.D.Remove(p.VM); e != nil {
				return e
			}
		}
		p.Binding = ""
		p.Generation++
		return a.phase(p, "retired")
	})
}
func (a *App) repair(p *core.Project) error {
	switch p.Phase {
	case "retired", "retiring", "importing":
		return errors.New("fenced record cannot be repaired into a writable project")
	}
	if _, e := os.Stat(a.swapPath(p)); e == nil {
		return a.finishSwap(p)
	} else if !errors.Is(e, os.ErrNotExist) {
		return e
	}
	state, e := a.state(p)
	if p.Phase == "running" && state == "running" {
		return errors.New("no interrupted transition; use bay stop for a running project")
	}
	if p.Phase == "stopping" {
		return a.stop(p)
	}
	if e != nil {
		return e
	}
	if p.Phase == "creating" || p.Phase == "failed" {
		if state == "stopped" {
			if e = a.D.Start(p.VM); e != nil {
				return e
			}
		}
		i, e := a.inspect(p)
		if e != nil || !i.Initialized || p.Revision == "" || p.Revision != i.Head {
			_ = a.D.Stop(p.VM)
			return errors.New("cannot certify partially enrolled checkout; archive/inspect before explicit destroy")
		}
	}
	if st, e := a.D.State(p.VM); e != nil {
		return e
	} else if st == "running" {
		if e = policy.Stop(a.S.Root, p); e != nil {
			return e
		}
		if e = a.D.Stop(p.VM); e != nil {
			return e
		}
	}
	return a.phase(p, "stopped")
}
func (a *App) swapPath(p *core.Project) string {
	return filepath.Join(a.S.Root, "projects", p.ID+".swap")
}
