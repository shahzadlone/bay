package workflow

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"time"

	"bay.local/bay/internal/core"
	"bay.local/bay/internal/msb"
)

var repoSegment = regexp.MustCompile(`^[A-Za-z0-9._-]+$`)
var repoHost = regexp.MustCompile(`^[A-Za-z0-9.-]+(:[0-9]+)?$`)

func validateDestination(id, remote, ref string) error {
	u, e := url.Parse(remote)
	if e != nil || u.Scheme != "https" || u.User != nil || !repoHost.MatchString(u.Host) || u.Hostname() == "" || u.Path == "" || u.RawQuery != "" || u.ForceQuery || u.Fragment != "" || strings.ContainsAny(remote, "%#") || !strings.HasSuffix(u.Path, ".git") {
		return errors.New("push URL must be a literal credential-free HTTPS Git repository URL ending in .git")
	}
	for _, s := range strings.Split(strings.TrimPrefix(u.Path, "/"), "/") {
		if s == "." || s == ".." || !repoSegment.MatchString(s) {
			return errors.New("invalid Git repository path")
		}
	}
	prefix := "refs/heads/bay-wip/" + id + "/"
	if !strings.HasPrefix(ref, prefix) || !core.ValidID(strings.TrimPrefix(ref, prefix)) {
		return fmt.Errorf("approve one exact private WIP ref: %s<slug>", prefix)
	}
	return nil
}

// Every git invocation runs outside all worktrees with a fresh HOME and no inherited config,
// hooks, templates, credential helpers, SSH/agent, proxies, traces, replace refs or file remotes from guest data.
func isolatedGit(dir, protocol string, args ...string) error {
	return gitWithTLS(dir, protocol, "", "", args...)
}
func gitWithTLS(dir, protocol, ca, token string, args ...string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	defer cancel()
	opts := []string{"-c", "core.hooksPath=/dev/null", "-c", "credential.helper=", "-c", "http.followRedirects=false", "-c", "http.sslVerify=true", "-c", "fetch.fsckObjects=true", "-c", "fetch.unpackLimit=1", "-c", "gc.auto=0", "-c", "push.followTags=false"}
	cmd := exec.CommandContext(ctx, "/usr/bin/git", append(opts, args...)...)
	cmd.Dir = dir
	cmd.Env = []string{"PATH=/usr/bin:/bin", "LC_ALL=C", "HOME=" + dir, "XDG_CONFIG_HOME=" + dir, "GIT_CONFIG_GLOBAL=/dev/null", "GIT_CONFIG_NOSYSTEM=1", "GIT_TERMINAL_PROMPT=0", "GIT_ASKPASS=/bin/false", "GIT_NO_REPLACE_OBJECTS=1", "GIT_ALLOW_PROTOCOL=" + protocol, "GIT_CEILING_DIRECTORIES=" + filepath.Dir(dir)}
	if ca != "" {
		cmd.Env = append(cmd.Env, "GIT_SSL_CAINFO="+ca)
	}
	if token != "" {
		cmd.Env = append(cmd.Env, "GIT_CONFIG_COUNT=1", "GIT_CONFIG_KEY_0=http.extraHeader", "GIT_CONFIG_VALUE_0=Authorization: Bearer "+token)
	}
	return cmd.Run()
}
func bearer(r io.Reader) (string, error) {
	b, e := io.ReadAll(io.LimitReader(r, 8193))
	if e != nil {
		return "", e
	}
	if len(b) > 8192 {
		return "", errors.New("bearer exceeds size limit")
	}
	s := strings.TrimSuffix(string(b), "\n")
	if s == "" {
		return "", errors.New("empty bearer")
	}
	for _, c := range s {
		if c < '!' || c > '~' {
			return "", errors.New("bearer contains whitespace or controls")
		}
	}
	return s, nil
}

type receipt struct {
	Bundle string `json:"bundle_sha256"`
	URL    string `json:"url"`
	Ref    string `json:"ref"`
	Status string `json:"status"`
}

func writeReceipt(path string, r receipt) error {
	b, e := json.Marshal(r)
	if e != nil {
		return e
	}
	return core.AtomicWrite(path, append(b, '\n'), 0600)
}
func checkpoint(s *core.Store, d *msb.Driver, args []string, out io.Writer) error {
	f := flags("checkpoint")
	id := f.String("id", "", "project ID")
	remote := f.String("push-url", "", "operator-approved destination")
	ref := f.String("approve-ref", "", "one exact private WIP ref")
	auth := f.Bool("bearer-stdin", false, "read HTTPS bearer on stdin")
	ca := f.String("ca-file", "", "operator CA for this HTTPS destination")
	if e := parse(f, args); e != nil {
		return e
	}
	if !core.ValidID(*id) {
		return errors.New("expected --id PROJECT")
	}
	if *remote != "" || *ref != "" || *auth || *ca != "" {
		if e := validateDestination(*id, *remote, *ref); e != nil {
			return e
		}
	}
	return locked(s, []string{*id}, func() error {
		p, e := s.Load(*id)
		if e != nil {
			return e
		}
		if p.Parent != "" {
			return errors.New("use worker result, not checkpoint, for a disposable worker")
		}
		if e = requireRunning(d, p); e != nil {
			return e
		}
		dir := filepath.Join(s.Root, "workflows", "checkpoints", p.ID)
		sum, path, e := capture(dir, ".bundle", bundleLimit, func(w io.Writer) error { return call(d, p.VM, []string{"checkpoint"}, nil, w) })
		if e != nil {
			return fmt.Errorf("checkpoint capture failed; no push attempted: %w", e)
		}
		// Verify self-containment with an empty object database; fetching HEAD never imports guest configuration, refs/notes or hooks.
		q, e := os.MkdirTemp(dir, ".verify-")
		if e != nil {
			return e
		}
		defer os.RemoveAll(q)
		if isolatedGit(q, "", "init", "--bare", "--template=", ".") != nil ||
			isolatedGit(q, "file", "fetch", "--no-tags", "--no-recurse-submodules", "--no-write-fetch-head", path, "HEAD:refs/heads/checkpoint") != nil ||
			isolatedGit(q, "", "fsck", "--strict", "--no-reflogs", "refs/heads/checkpoint") != nil {
			return fmt.Errorf("could not verify self-contained checkpoint HEAD; unverified capture %s, no push attempted", path)
		}
		if _, e = fmt.Fprintf(out, "local checkpoint sha256=%s bundle=%s\n", sum, path); e != nil {
			return e
		}
		if *remote == "" {
			_, e = fmt.Fprintln(out, "not published (local only)")
			return e
		}
		if p.Network == "off" {
			return errors.New("strict-off forbids checkpoint publication; local backup retained, no credential read or push attempted")
		}
		key := sha256.Sum256([]byte(*ref))
		journal := filepath.Join(dir, "push-"+hex.EncodeToString(key[:])+".json")
		if _, e = os.Stat(journal); e == nil {
			return fmt.Errorf("ref already attempted; no push replayed. Inspect remote and receipt %s", journal)
		} else if !errors.Is(e, os.ErrNotExist) {
			return e
		}
		if *ca != "" {
			st, e := os.Stat(*ca)
			if e != nil {
				return e
			}
			if !filepath.IsAbs(*ca) || !st.Mode().IsRegular() {
				return errors.New("ca-file must be an absolute regular CA certificate file")
			}
		}
		token := ""
		if *auth {
			token, e = bearer(os.Stdin)
			if e != nil {
				return fmt.Errorf("publication not attempted: %w", e)
			}
		}
		r := receipt{sum, *remote, *ref, "attempted-unconfirmed"}
		if e = writeReceipt(journal, r); e != nil {
			return fmt.Errorf("no push attempted: %w", e)
		}
		if e = gitWithTLS(q, "https", *ca, token, "push", "--no-verify", "--no-signed", "--porcelain", *remote, "refs/heads/checkpoint:"+*ref); e != nil {
			return fmt.Errorf("publication NOT confirmed (%w); check remote ref before any further action; receipt %s; local bundle retained", e, journal)
		}
		r.Status = "confirmed"
		if e = writeReceipt(journal, r); e != nil {
			return fmt.Errorf("push acknowledged, could not record confirmation: %w", e)
		}
		_, e = fmt.Fprintf(out, "publication confirmed: %s %s\n", *remote, *ref)
		return e
	})
}
