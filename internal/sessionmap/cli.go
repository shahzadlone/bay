package sessionmap

import (
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"slices"
	"sort"
	"strings"
	"syscall"
)

const usage = `session-map [--map FILE] [COMMAND]
  (no command)                       open the terminal tree in this pane
  init                               create an empty map
  list [--json]                      list entries and current status
  add [--parent GROUP] group NAME | local NAME | bay NAME BAY_ID
  rename ENTRY NAME                  change the display name
  reparent ENTRY [GROUP]             move to a group, or to the root
  retarget ENTRY local | bay BAY_ID    change target without changing entry ID
  remove ENTRY                       remove a leaf or empty group
  recipe (--repo HTTPS_URL --digest SHA256 | --clear) ENTRY
  bind-recipe ENTRY /ABS/REVIEWED_RECIPE     approve local bytes for fresh enrollment
  enroll --fresh ENTRY                       create new project; never recover or open
  bind ENTRY DIR -- /ABS/PROGRAM [ARG ...]  authorize a local launch
  unbind ENTRY | bindings            revoke or inspect local authorizations
  import-folders [--parent GROUP] [--apply] DIR   preview or add unbound entries
  open ENTRY                         open the target in the current terminal`

func flags(name string) *flag.FlagSet {
	f := flag.NewFlagSet(name, flag.ContinueOnError)
	f.SetOutput(io.Discard)
	return f
}
func Run(args []string) error {
	f := flags("session-map")
	mp := f.String("map", "", "portable map path")
	if err := f.Parse(args); err != nil {
		if err == flag.ErrHelp {
			fmt.Println(usage)
			return nil
		}
		return err
	}
	args = f.Args()
	if len(args) == 1 && (args[0] == "help" || args[0] == "--help") {
		fmt.Println(usage)
		return nil
	}
	s, err := locations(*mp)
	if err != nil {
		return err
	}
	cmd := "tui"
	if len(args) > 0 {
		cmd, args = args[0], args[1:]
	}
	return s.command(cmd, args, os.Stdout)
}
func (s store) command(cmd string, args []string, out io.Writer) error {
	bad := func() error { return fmt.Errorf("invalid arguments for %s; see session-map --help", cmd) }
	if cmd == "init" {
		if len(args) != 0 {
			return bad()
		}
		if err := os.MkdirAll(filepath.Dir(s.path), 0700); err != nil {
			return err
		}
		return s.locked(func() error {
			_, err := os.Lstat(s.path)
			if err == nil {
				return errors.New("map already exists")
			}
			if !errors.Is(err, os.ErrNotExist) {
				return err
			}
			return save(s.path, tree{1, []entry{}})
		})
	}
	switch cmd {
	case "tui", "open", "list", "bindings", "enroll":
		t, err := s.load()
		if err != nil {
			return err
		}
		b, err := s.bindings()
		if err != nil {
			return err
		}
		switch cmd {
		case "bindings":
			if len(args) != 0 {
				return bad()
			}
			return json.NewEncoder(out).Encode(b)
		case "enroll":
			if len(args) != 2 || args[0] != "--fresh" {
				return bad()
			}
			i := t.index(args[1])
			if i < 0 {
				return errors.New("entry not found")
			}
			return s.enroll(t.Entries[i], b[args[1]].Recipe, out)
		case "open":
			if len(args) != 1 {
				return bad()
			}
			i := t.index(args[0])
			if i < 0 {
				return errors.New("entry not found")
			}
			return launch(t.Entries[i], b)
		case "tui":
			if len(args) != 0 {
				return bad()
			}
			v := newView(&t, b)
			id, err := pick(v, os.Stdin, os.Stdout)
			if err != nil || id == "" {
				return err
			}
			if v.fresh {
				return s.enroll(t.Entries[t.index(id)], b[id].Recipe, out)
			}
			return s.openSelection(t.Entries[t.index(id)], b)
		case "list":
			if len(args) > 1 || (len(args) == 1 && args[0] != "--json") {
				return bad()
			}
			v := newView(&t, b)
			v.refresh()
			for _, e := range t.Entries {
				v.expanded[e.ID] = true
			}
			rows := v.rows()
			type listed struct {
				entry
				Status string `json:"status"`
			}
			var all []listed
			if len(args) == 1 {
				all = make([]listed, 0, len(rows))
			}
			for _, r := range rows {
				status := v.status(r.e)
				if len(args) == 1 {
					all = append(all, listed{r.e, status})
				} else {
					if _, err = fmt.Fprintf(out, "%s  %s%s  %s\n", r.e.ID, strings.Repeat("  ", r.depth), r.e.Name, status); err != nil {
						return err
					}
				}
			}
			if len(args) == 1 {
				return json.NewEncoder(out).Encode(all)
			}
			return nil
		}
	}
	switch cmd {
	case "add", "rename", "reparent", "retarget", "remove", "bind", "unbind", "recipe", "bind-recipe", "import-folders":
	default:
		return fmt.Errorf("unknown command %q; see session-map --help", cmd)
	}
	return s.locked(func() error {
		t, err := s.load()
		if err != nil {
			return err
		}
		var newIDs []string
		var revoke string
		if cmd == "recipe" {
			return s.setRecipe(&t, args)
		}
		switch cmd {
		case "add", "import-folders":
			f := flags(cmd)
			par := f.String("parent", "", "group entry ID")
			apply := false
			if cmd == "import-folders" {
				f.BoolVar(&apply, "apply", false, "write entries")
			}
			if err := f.Parse(args); err != nil {
				return err
			}
			args = f.Args()
			if *par != "" {
				i := t.index(*par)
				if i < 0 || t.Entries[i].Kind != "group" {
					return errors.New("parent must be a group")
				}
			}
			add := func(kind, name, bay string) error {
				id, err := newID()
				if err != nil {
					return err
				}
				newIDs = append(newIDs, id)
				t.Entries = append(t.Entries, entry{ID: id, Parent: *par, Name: name, Kind: kind, Bay: bay})
				return nil
			}
			if cmd == "add" {
				if !(len(args) == 2 && (args[0] == "local" || args[0] == "group") || len(args) == 3 && args[0] == "bay") {
					return bad()
				}
				bay := ""
				if len(args) == 3 {
					bay = args[2]
				}
				if err = add(args[0], args[1], bay); err != nil {
					return err
				}
			} else {
				if len(args) != 1 {
					return bad()
				}
				dirs, err := os.ReadDir(args[0])
				if err != nil {
					return err
				}
				taken := map[string]bool{}
				for _, e := range t.Entries {
					if e.Parent == *par {
						taken[e.Name] = true
					}
				}
				names := []string{}
				for _, d := range dirs {
					if d.IsDir() && !strings.HasPrefix(d.Name(), ".") && !taken[d.Name()] {
						if !cleanName(d.Name()) {
							return fmt.Errorf("unsafe folder name %q", d.Name())
						}
						names = append(names, d.Name())
					}
				}
				if !apply {
					return json.NewEncoder(out).Encode(names)
				}
				for _, name := range names {
					if err = add("local", name, ""); err != nil {
						return err
					}
				}
				if len(names) == 0 {
					return nil
				}
			}
		default:
			if len(args) == 0 {
				return bad()
			}
			i := t.index(args[0])
			if i < 0 {
				return fmt.Errorf("entry %q not found", args[0])
			}
			e := &t.Entries[i]
			switch cmd {
			case "bind-recipe":
				return s.bindRecipe(*e, args[1:])
			case "rename":
				if len(args) != 2 {
					return bad()
				}
				e.Name = args[1]
			case "reparent":
				if len(args) > 2 {
					return bad()
				}
				e.Parent = ""
				if len(args) == 2 {
					e.Parent = args[1]
				}
			case "retarget":
				if e.Kind == "group" || !(len(args) == 2 && args[1] == "local" || len(args) == 3 && args[1] == "bay") {
					return bad()
				}
				if e.Kind != args[1] || (len(args) == 3 && e.Bay != args[2]) {
					e.Repo, e.Digest = "", ""
					revoke = e.ID
				}
				e.Kind, e.Bay = args[1], ""
				if len(args) == 3 {
					e.Bay = args[2]
				}
			case "remove":
				if len(args) != 1 {
					return bad()
				}
				for _, item := range t.Entries {
					if item.Parent == e.ID {
						return errors.New("group is not empty")
					}
				}
				revoke = e.ID
				t.Entries = append(t.Entries[:i], t.Entries[i+1:]...)
			case "bind", "unbind":
				if cmd == "bind" && e.Kind != "local" {
					return errors.New("only local entries accept machine bindings")
				}
				b, err := s.bindings()
				if err != nil {
					return err
				}
				if cmd == "unbind" {
					if len(args) != 1 {
						return bad()
					}
					if _, ok := b[e.ID]; !ok {
						return errors.New("entry is not bound")
					}
					delete(b, e.ID)
				} else {
					if len(args) < 4 || args[2] != "--" || !filepath.IsAbs(args[3]) {
						return bad()
					}
					cwd, err := filepath.Abs(args[1])
					if err != nil {
						return err
					}
					cwd, err = filepath.EvalSymlinks(cwd)
					if err != nil {
						return err
					}
					d, err := os.Stat(cwd)
					if err != nil {
						return err
					}
					if !d.IsDir() {
						return errors.New("binding cwd is not a directory")
					}
					p, err := os.Stat(args[3])
					if err != nil {
						return err
					}
					if !p.Mode().IsRegular() || syscall.Access(args[3], 1) != nil {
						return errors.New("binding program is not executable")
					}
					if !validBindingText(cwd, args[3:]) {
						return errors.New("binding contains non-UTF-8 bytes")
					}
					b[e.ID] = binding{Dir: cwd, Argv: args[3:]}
				}
				return s.saveBindings(b)
			}
		}
		if err = t.validate(); err != nil {
			return err
		}
		// On an interrupted remove/retarget, losing an authorization is safer
		// than leaving an obsolete authorization usable by a recycled ID.
		if revoke != "" {
			if err = s.revoke(revoke); err != nil {
				return err
			}
		}
		if err = save(s.path, t); err != nil {
			return err
		}
		for _, id := range newIDs {
			if _, err = fmt.Fprintln(out, id); err != nil {
				return err
			}
		}
		return nil
	})
}
func (v *view) childrenIndex() {
	v.children = make(map[string][]entry)
	for _, e := range v.tree.Entries {
		v.children[e.Parent] = append(v.children[e.Parent], e)
	}
	for _, level := range v.children {
		sort.SliceStable(level, func(i, j int) bool { return level[i].Name < level[j].Name })
	}
}

// Never launch a newly substituted target or a revoked/changed binding from a stale picker.
func (s store) openSelection(selected entry, previous map[string]binding) error {
	t, err := s.load()
	if err != nil {
		return err
	}
	i := t.index(selected.ID)
	if i < 0 || t.Entries[i].Kind != selected.Kind || t.Entries[i].Bay != selected.Bay {
		return errors.New("target changed; reopen the picker")
	}
	if selected.Kind == "local" {
		current, err := s.bindings()
		if err != nil {
			return err
		}
		old := previous[selected.ID]
		now, ok := current[selected.ID]
		if !ok || old.Dir != now.Dir || !slices.Equal(old.Argv, now.Argv) {
			return errors.New("launch authorization changed; reopen the picker")
		}
	}
	return launch(selected, previous)
}
