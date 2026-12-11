package guest

import (
	"bufio"
	"bytes"
	"crypto/rand"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"regexp"
	"strings"
	"syscall"
)

const home = "/home/dev"
const stateDir = home + "/.bay"

var uuid = regexp.MustCompile(`^[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}$`)

type Config struct {
	Mode         string   `json:"mode"`
	Argv         []string `json:"argv,omitempty"`
	Cwd          string   `json:"cwd"`
	Conversation string   `json:"conversation,omitempty"`
}
type record struct {
	Config      Config
	LastCwd     string
	ID          string
	Verified    bool
	IdleStopped bool
}
type status struct {
	Mode         string `json:"mode"`
	Initialized  bool   `json:"initialized"`
	Live         bool   `json:"live"`
	Pane         string `json:"pane"`
	Cwd          string `json:"cwd"`
	Head         string `json:"head"`
	Conversation string `json:"conversation"`
}

func validDir(path string) error {
	if path != "/" && filepath.Clean(path) != path || !filepath.IsAbs(path) || strings.ContainsAny(path, "\x00\r\n") {
		return errors.New("expected normalized absolute guest cwd")
	}
	resolved, e := filepath.EvalSymlinks(path)
	if e != nil {
		return e
	}
	if path != repo && !strings.HasPrefix(path, repo+"/") || resolved != repo && !strings.HasPrefix(resolved, repo+"/") {
		return errors.New("cwd must be inside /work/repo")
	}
	s, e := os.Stat(path)
	if e != nil {
		return e
	}
	if !s.IsDir() {
		return errors.New("cwd is not a directory")
	}
	return nil
}
func (c Config) validate() error {
	switch c.Mode {
	case "exec":
		if len(c.Argv) == 0 || c.Argv[0] == "" {
			return errors.New("exec needs argv")
		}
	case "none":
		if len(c.Argv) != 0 {
			return errors.New("none cannot have argv")
		}
	case "shell":
		if len(c.Argv) > 0 && c.Argv[0] == "" {
			return errors.New("empty shell binary")
		}
	case "omp", "pi":
		if len(c.Argv) > 0 {
			if c.Argv[0] != c.Mode && c.Argv[0] != "/usr/local/bin/"+c.Mode {
				return fmt.Errorf("expected %s binary", c.Mode)
			}
			for i := 1; i < len(c.Argv); i++ {
				a := c.Argv[i]
				switch {
				case a == "--offline" || c.Mode == "omp" && a == "--auto-approve" || c.Mode == "pi" && a == "--approve":
				case a == "--model" || a == "--provider" || a == "--thinking":
					i++
					if i >= len(c.Argv) || c.Argv[i] == "" || strings.HasPrefix(c.Argv[i], "-") {
						return errors.New("expected omp option value")
					}
				case strings.HasPrefix(a, "--model=") || strings.HasPrefix(a, "--provider=") || strings.HasPrefix(a, "--thinking="):
				default:
					return fmt.Errorf("unsupported exact-resume option %q; use exec for unrestricted argv", a)
				}
			}
		}
	default:
		return errors.New("unknown entry mode")
	}
	for _, s := range c.Argv {
		if strings.IndexByte(s, 0) >= 0 {
			return errors.New("NUL in argument")
		}
	}
	return validDir(c.Cwd)
}
func readRecord() (record, error) {
	b, e := os.ReadFile(stateDir + "/terminal.json")
	if os.IsNotExist(e) {
		return record{Config: Config{Mode: "shell", Cwd: repo}}, nil
	}
	var r record
	if e == nil {
		e = json.Unmarshal(b, &r)
	}
	return r, e
}
func (r record) save() error {
	f, e := os.CreateTemp(stateDir, ".state-")
	if e != nil {
		return e
	}
	defer os.Remove(f.Name())
	e = json.NewEncoder(f).Encode(r)
	if e == nil {
		e = f.Sync()
	}
	ce := f.Close()
	if e != nil {
		return e
	}
	if ce != nil {
		return ce
	}
	return os.Rename(f.Name(), stateDir+"/terminal.json")
}
func tm(a ...string) *exec.Cmd {
	c := exec.Command("tmux", append([]string{"-S", stateDir + "/tmux.sock", "-f", "/dev/null"}, a...)...)
	c.Stderr = os.Stderr
	return c
}
func pane() (string, string, error) {
	c := tm("display-message", "-p", "-t", "=bay:", "#{pane_id}\n#{pane_current_path}")
	c.Stderr = nil
	b, e := c.Output()
	if e != nil {
		if x, ok := e.(*exec.ExitError); ok && x.ExitCode() == 1 {
			return "", "", nil
		}
		return "", "", e
	}
	id, dir, ok := strings.Cut(strings.TrimSuffix(string(b), "\n"), "\n")
	if !ok || !strings.HasPrefix(id, "%") {
		return "", "", nil
	}
	return id, dir, nil
}
func history(root, id string) (string, error) {
	found := ""
	e := filepath.WalkDir(root, func(p string, d fs.DirEntry, e error) error {
		if e != nil {
			return e
		}
		if !d.Type().IsRegular() || !strings.HasSuffix(d.Name(), id+".jsonl") {
			return nil
		}
		f, e := os.Open(p)
		if e != nil {
			return e
		}
		defer f.Close()
		reader := bufio.NewReaderSize(io.LimitReader(f, 131072), 65536)
		var h struct{ Type, ID, Cwd string }
		next := func() error {
			line, e := reader.ReadSlice('\n')
			if e != nil {
				return e
			}
			h.Type, h.ID = "", ""
			return json.Unmarshal(line, &h)
		}
		if e = next(); e != nil {
			return e
		}
		if h.Type == "title" {
			if e = next(); e != nil {
				return e
			}
		}
		if h.Type != "session" || h.ID != id {
			return errors.New("native history header mismatch")
		}
		if h.Cwd != repo && !strings.HasPrefix(h.Cwd, repo+"/") || filepath.Clean(h.Cwd) != h.Cwd {
			return errors.New("native history cwd outside project")
		}
		if found != "" {
			return errors.New("ambiguous native history")
		}
		found = p
		return nil
	})
	if os.IsNotExist(e) {
		return "", nil
	}
	return found, e
}
func generateID() (string, error) {
	var b [16]byte
	if _, e := rand.Read(b[:]); e != nil {
		return "", e
	}
	b[6] = b[6]&15 | 64
	b[8] = b[8]&63 | 128
	return fmt.Sprintf("%x-%x-%x-%x-%x", b[:4], b[4:6], b[6:8], b[8:10], b[10:]), nil
}
func replace(dir string, args []string) error {
	if len(args) == 0 {
		return errors.New("missing argv")
	}
	if e := os.Chdir(dir); e != nil {
		return e
	}
	p, e := exec.LookPath(args[0])
	if e != nil {
		return e
	}
	return syscall.Exec(p, args, os.Environ())
}
func Run(args []string) error {
	if len(args) == 0 {
		return errors.New("missing guest command")
	}
	action, rest := args[0], args[1:]
	switch action {
	case "entry-session":
		return entrySession(rest)
	case "launch":
		if len(rest) > 0 && native(filepath.Base(rest[0])) {
			if e := prepareNative(filepath.Base(rest[0])); e != nil {
				return e
			}
		}
		return replace(".", rest)
	case "init":
		if len(rest) == 0 {
			return initRepo("")
		}
		if len(rest) == 1 {
			return initRepo(rest[0])
		}
		return errors.New("init accepts one remote")
	case "exec":
		if len(rest) < 2 || rest[0] != "--" {
			return errors.New("exec needs -- argv")
		}
		return replace(repo, rest[1:])
	case "worker-apply", "worker-tree", "worker-seed", "worker-patch":
		return transfer(action, rest)
	}
	if len(rest) != 0 {
		return errors.New("unexpected arguments")
	}
	switch action {
	case "checkpoint", "checkpoint-state":
		return transfer(action, nil)
	}
	if e := os.MkdirAll(stateDir, 0700); e != nil {
		return e
	}
	lock, e := os.OpenFile(stateDir+"/lock", os.O_CREATE|os.O_RDWR, 0600)
	if e != nil {
		return e
	}
	defer lock.Close()
	if e = syscall.Flock(int(lock.Fd()), syscall.LOCK_EX); e != nil {
		return e
	}
	r, e := readRecord()
	if e != nil {
		return e
	}
	id, cwd, e := pane()
	if e != nil {
		return e
	}
	if cwd != "" {
		r.LastCwd = cwd
	}
	if r.LastCwd == "" {
		r.LastCwd = r.Config.Cwd
	}
	if id != "" && native(r.Config.Mode) {
		active, e := activeID(r.Config.Mode)
		if e != nil {
			return e
		}
		if active != "" && active != r.ID {
			r.ID = active
			r.Verified, r.IdleStopped = false, false
			if e = r.save(); e != nil {
				return e
			}
		}
	}
	hist := ""
	if r.ID != "" && native(r.Config.Mode) {
		hist, e = history(home+"/."+r.Config.Mode+"/agent/sessions", r.ID)
		if e != nil {
			return e
		}
		if hist != "" && !r.Verified {
			r.Verified = true
			r.IdleStopped = false
			if e = r.save(); e != nil {
				return e
			}
		}
	}
	switch action {
	case "inspect":
		s := status{Mode: r.Config.Mode, Live: id != "", Pane: id, Cwd: r.LastCwd}
		if hist != "" {
			s.Conversation = r.ID
		}
		if _, e = os.Stat(repo + "/.git"); e == nil {
			s.Head, e = output(git("rev-parse", "--verify", "HEAD"))
			if e != nil {
				return e
			}
			s.Initialized = true
		} else if !os.IsNotExist(e) {
			return e
		}
		return json.NewEncoder(os.Stdout).Encode(s)
	case "configure":
		b, e := io.ReadAll(io.LimitReader(os.Stdin, 65537))
		if e != nil {
			return e
		}
		if len(b) > 65536 {
			return errors.New("configuration too large")
		}
		dec := json.NewDecoder(bytes.NewReader(b))
		dec.DisallowUnknownFields()
		var c Config
		if e = dec.Decode(&c); e != nil {
			return e
		}
		if dec.Decode(new(any)) != io.EOF {
			return errors.New("trailing config")
		}
		if c.Cwd == "" {
			c.Cwd = repo
		}
		if e = c.validate(); e != nil {
			return e
		}
		if c.Mode != r.Config.Mode {
			r.ID = ""
			r.Verified, r.IdleStopped = false, false
		}
		if c.Conversation != "" {
			if !native(c.Mode) || !uuid.MatchString(c.Conversation) {
				return errors.New("invalid native session UUID")
			}
			if r.ID != c.Conversation {
				if id != "" {
					return errors.New("another conversation is live")
				}
				r.ID = c.Conversation
			}
			r.Verified, r.IdleStopped = true, false
			c.Conversation = ""
			if reflect.DeepEqual(c, r.Config) {
				return r.save()
			}
		}
		if reflect.DeepEqual(c, r.Config) {
			return nil
		}
		if id != "" {
			return errors.New("quiesce live terminal before reconfiguring")
		}
		if e = clearEntry(); e != nil {
			return e
		}
		r.Config = c
		r.LastCwd = c.Cwd
		return r.save()
	case "reset-entry":
		if id != "" {
			return errors.New("quiesce terminal before replaying an entry")
		}
		return clearEntry()
	case "capture", "quiesce":
		if e = r.save(); e != nil {
			return e
		}
		if action == "quiesce" && id != "" {
			if native(r.Config.Mode) {
				if e = stopNative(id); e != nil {
					return e
				}
				if !r.Verified {
					h, e := history(home+"/."+r.Config.Mode+"/agent/sessions", r.ID)
					if e != nil {
						return e
					}
					r.Verified = h != ""
					r.IdleStopped = h == ""
					return r.save()
				}
				return nil
			}
			return tm("kill-session", "-t", "=bay").Run()
		}
		return nil
	case "attach", "open", "ensure":
		if r.Config.Mode == "none" && action == "ensure" {
			return nil
		}
		if e = r.Config.validate(); e != nil {
			return e
		}
		if id == "" && (action != "attach" || r.Config.Mode == "none") {
			entry := r.Config.Argv
			switch r.Config.Mode {
			case "shell", "none":
				if len(entry) == 0 {
					entry = []string{"/bin/sh", "-i"}
				}
			case "omp", "pi":
				if len(entry) == 0 {
					entry = []string{r.Config.Mode}
				}
				if _, e = exec.LookPath(entry[0]); e != nil {
					return e
				}
				if r.Config.Mode == "pi" {
					entry = append(entry, "--session-dir", home+"/.pi/agent/sessions", "--extension", "/usr/local/share/bay/pi-session.mjs")
				}
				if r.ID != "" && hist == "" && (r.Verified || !r.IdleStopped) {
					return errors.New("expected exact native history is missing; refusing fresh start")
				}
				if hist != "" {
					flag := "--resume"
					if r.Config.Mode == "pi" {
						flag = "--session"
					}
					entry = append(entry, flag, hist)
				} else {
					if r.ID == "" {
						r.ID, e = generateID()
						if e != nil {
							return e
						}
					}
					r.IdleStopped = false
					entry = append(entry, "--session-id", r.ID)
				}
			}
			if e = validDir(r.LastCwd); e != nil {
				return e
			}
			if e = r.save(); e != nil {
				return e
			}
			a := []string{"new-session", "-d", "-s", "bay", "-c", r.LastCwd, "--", "/usr/local/bin/bay-guest", "launch"}
			if r.Config.Mode == "exec" {
				a[len(a)-1] = "entry-session"
			}
			a = append(a, entry...)
			if e = tm(a...).Run(); e != nil {
				return e
			}
		}
		if action == "ensure" {
			return nil
		}
		lock.Close()
		c := tm("attach-session", "-t", "=bay")
		c.Stdin, c.Stdout = os.Stdin, os.Stdout
		return c.Run()
	default:
		return errors.New("unknown guest command")
	}
}
