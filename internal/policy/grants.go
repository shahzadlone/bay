// Package policy owns host-side network authority. Its state never enters a VM or snapshot.
package policy

import (
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"net"
	"net/url"
	"os"
	"path"
	"path/filepath"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"syscall"
	"time"

	"bay.local/bay/internal/core"
)

type grant struct {
	Name      string    `json:"name"`
	URL       string    `json:"url"`
	Kind      string    `json:"kind"`
	Model     string    `json:"model,omitempty"`
	Operation string    `json:"operation,omitempty"`
	Expires   time.Time `json:"expires"`
	Header    string    `json:"header,omitempty"`
	Secret    string    `json:"secret,omitempty"`
}

var cleanPath = regexp.MustCompile(`^(/[A-Za-z0-9_~.-]+)+$`)
var dnsName = regexp.MustCompile(`^([a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$`)

func (g grant) endpoint() (*url.URL, error) {
	u, err := url.Parse(g.URL)
	if err != nil || u.User != nil || u.Opaque != "" || u.Host == "" || u.Hostname() == "" || !cleanPath.MatchString(u.Path) || path.Clean(u.Path) != u.Path || u.RawPath != "" || strings.ContainsAny(g.URL, "?#%\\") {
		return nil, errors.New("expected canonical absolute service URL with an exact path (no credentials, escapes, query or fragment)")
	}
	host := u.Hostname()
	ip := net.ParseIP(host)
	if ip == nil && (!dnsName.MatchString(host) || len(host) > 253) {
		return nil, errors.New("expected a lowercase DNS name or IP literal")
	}
	local := ip != nil && ip.IsLoopback()
	if u.Scheme != "https" && !(u.Scheme == "http" && local) {
		return nil, errors.New("HTTPS required except for explicit loopback service IPs")
	}
	if strings.HasSuffix(u.Host, ":") {
		return nil, errors.New("empty port")
	}
	if u.Port() != "" {
		n, e := strconv.Atoi(u.Port())
		if e != nil || n < 1 || n > 65535 {
			return nil, errors.New("invalid port")
		}
	}
	if local {
		p, _ := strconv.Atoi(u.Port())
		if p < 1024 {
			return nil, errors.New("local services require an explicit unprivileged port")
		}
	}
	switch g.Kind {
	case "model":
		if !strings.HasSuffix(u.Path, "/chat/completions") || g.Model == "" || len(g.Model) > 256 || strings.ContainsAny(g.Model, "\r\n\x00") {
			return nil, errors.New("model grants require a chat/completions endpoint and an exact model ID")
		}
	case "git":
		if !strings.HasSuffix(u.Path, ".git") || (g.Operation != "fetch" && g.Operation != "push") {
			return nil, errors.New("Git grants require an exact .git repository URL and fetch or push operation")
		}
	default:
		return nil, errors.New("unknown grant kind")
	}
	return u, nil
}
func grantsDir(root, vm string) string { return filepath.Join(root, "authority", vm) }
func readGrant(r io.Reader) (grant, error) {
	var g grant
	err := json.NewDecoder(io.LimitReader(r, 32768)).Decode(&g)
	return g, err
}

// Run implements the host-only operator CLI. A guest cannot reach this interface over vsock.
func Run(root string, args []string, out io.Writer) error {
	if len(args) > 0 && args[0] == "_serve" {
		return serveChild(root, args[1:])
	}
	usage := errors.New("policy: grant-model|grant-git [flags] PROJECT NAME; list PROJECT; revoke PROJECT NAME")
	if len(args) == 0 {
		return usage
	}
	cmd := args[0]
	f := flag.NewFlagSet("policy", flag.ContinueOnError)
	f.SetOutput(io.Discard)
	var g grant
	var ttl time.Duration
	var cred bool
	switch cmd {
	case "grant-model", "grant-git":
		g.Kind = strings.TrimPrefix(cmd, "grant-")
		f.StringVar(&g.URL, "url", "", "exact endpoint")
		f.DurationVar(&ttl, "ttl", 0, "grant lifetime (required, maximum 24h)")
		f.StringVar(&g.Header, "header", "", "Authorization or X-Api-Key")
		f.BoolVar(&cred, "credential-stdin", false, "read complete credential header value from stdin")
		if g.Kind == "model" {
			f.StringVar(&g.Model, "model", "", "allowed model")
		} else {
			f.StringVar(&g.Operation, "operation", "", "fetch or push")
		}
	case "revoke", "list":
	default:
		return usage
	}
	if err := f.Parse(args[1:]); err != nil {
		return usage
	}
	a := f.Args()
	if (cmd == "list" && len(a) != 1) || (cmd != "list" && (len(a) != 2 || !core.ValidID(a[1]))) || !core.ValidID(a[0]) {
		return usage
	}
	s, err := core.Open(root)
	if err != nil {
		return err
	}
	unlock, err := s.Lock(a[0])
	if err != nil {
		return err
	}
	defer unlock()
	p, err := s.Load(a[0])
	if err != nil {
		return err
	}
	if !core.ValidID(p.VM) {
		return errors.New("invalid VM identity")
	}
	dir := grantsDir(root, p.VM)
	if cmd == "list" {
		entries, e := os.ReadDir(dir)
		if e != nil && !os.IsNotExist(e) {
			return e
		}
		gs := []grant{}
		for _, v := range entries {
			if !strings.HasSuffix(v.Name(), ".json") {
				continue
			}
			b, e := os.ReadFile(filepath.Join(dir, v.Name()))
			if e != nil {
				return e
			}
			var item grant
			if e = json.Unmarshal(b, &item); e != nil {
				return errors.New("unreadable host grant")
			}
			item.Secret = ""
			gs = append(gs, item)
		}
		sort.Slice(gs, func(i, j int) bool { return gs[i].Name < gs[j].Name })
		return json.NewEncoder(out).Encode(gs)
	}
	g.Name = a[1]
	file := filepath.Join(dir, g.Name+".json")
	if cmd == "revoke" {
		h, e := os.Open(file)
		if e != nil {
			return e
		}
		defer h.Close()
		if e = os.Remove(file); e != nil {
			return e
		} // Unlink first to deny new admissions; wait for cancelled requests holding this inode.
		if e = core.SyncDir(dir); e != nil {
			return e
		}
		return syscall.Flock(int(h.Fd()), syscall.LOCK_EX)
	}
	if p.Network != "balanced" || p.Parent != "" || p.Phase == "retired" {
		return errors.New("grants require an active balanced project")
	}
	if _, err = g.endpoint(); err != nil {
		return err
	}
	if ttl <= 0 || ttl > 24*time.Hour {
		return errors.New("--ttl must be positive and at most 24h")
	}
	if cred != (g.Header != "") || (cred && g.Header != "Authorization" && g.Header != "X-Api-Key") {
		return errors.New("use --credential-stdin together with --header Authorization or X-Api-Key")
	}
	if cred {
		b, e := io.ReadAll(io.LimitReader(os.Stdin, 8193))
		if e != nil || len(b) > 8192 {
			return errors.New("credential unreadable or too long")
		}
		g.Secret = strings.TrimSuffix(strings.TrimSuffix(string(b), "\n"), "\r")
		if g.Secret == "" || strings.IndexFunc(g.Secret, func(r rune) bool { return r < ' ' || r > '~' }) >= 0 {
			return errors.New("invalid header value")
		}
	}
	if err = os.MkdirAll(dir, 0700); err != nil {
		return err
	}
	if _, err = os.Lstat(file); err == nil {
		return errors.New("grant name exists; revoke before replacing")
	} else if !os.IsNotExist(err) {
		return err
	}
	g.Expires = time.Now().UTC().Add(ttl)
	b, err := json.Marshal(g)
	if err != nil {
		return err
	}
	if err = core.AtomicWrite(file, b, 0600); err != nil {
		return err
	}
	_, err = fmt.Fprintf(out, "%s grant %s expires %s\n", g.Kind, g.Name, g.Expires.Format(time.RFC3339))
	return err
}
