package workflow

import (
	"context"
	"encoding/base64"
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
	return runGit(dir, protocol, "", "", nil, args...)
}
func runGit(dir, protocol, ca, authorization string, out io.Writer, args ...string) error {
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	defer cancel()
	opts := []string{"-c", "core.hooksPath=/dev/null", "-c", "credential.helper=", "-c", "http.followRedirects=false", "-c", "http.sslVerify=true", "-c", "fetch.fsckObjects=true", "-c", "fetch.unpackLimit=1", "-c", "gc.auto=0", "-c", "push.followTags=false"}
	cmd := exec.CommandContext(ctx, "/usr/bin/git", append(opts, args...)...)
	cmd.Dir = dir
	cmd.Stdout = out
	cmd.Env = []string{"PATH=/usr/bin:/bin", "LC_ALL=C", "HOME=" + dir, "XDG_CONFIG_HOME=" + dir, "GIT_CONFIG_GLOBAL=/dev/null", "GIT_CONFIG_NOSYSTEM=1", "GIT_TERMINAL_PROMPT=0", "GIT_ASKPASS=/bin/false", "GIT_NO_REPLACE_OBJECTS=1", "GIT_ALLOW_PROTOCOL=" + protocol, "GIT_CEILING_DIRECTORIES=" + filepath.Dir(dir)}
	if ca != "" {
		cmd.Env = append(cmd.Env, "GIT_SSL_CAINFO="+ca)
	}
	if authorization != "" {
		cmd.Env = append(cmd.Env, "GIT_CONFIG_COUNT=1", "GIT_CONFIG_KEY_0=http.extraHeader", "GIT_CONFIG_VALUE_0=Authorization: "+authorization)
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
	Commit string `json:"git_commit,omitempty"`
	Bundle string `json:"bundle_sha256"`
	URL    string `json:"url"`
	Ref    string `json:"ref"`
	Status string `json:"status"`
}

func writeJSON(path string, r any) error {
	b, e := json.Marshal(r)
	if e != nil {
		return e
	}
	return core.AtomicWrite(path, append(b, '\n'), 0600)
}

func receiptPath(dir, ref string) string {
	key := sha256.Sum256([]byte(ref))
	return filepath.Join(dir, "push-"+hex.EncodeToString(key[:])+".json")
}

func checkpoint(s *core.Store, d *msb.Driver, args []string, out io.Writer) error {
	f := flags("checkpoint")
	id := f.String("id", "", "project ID")
	remote := f.String("push-url", "", "operator-approved destination")
	ref := f.String("approve-ref", "", "one exact private WIP ref")
	auth := f.Bool("bearer-stdin", false, "read HTTPS bearer on stdin")
	ca := f.String("ca-file", "", "operator CA for this HTTPS destination")
	github := f.Bool("github-token-stdin", false, "read a Git HTTPS password/token for x-access-token on stdin")
	changed := f.Bool("if-changed", false, "checkpoint only changed states of a running project")
	prefix := f.String("approve-prefix", "", "approve one private autosave ref prefix")
	status := f.Bool("status", false, "show latest autosave and last confirmed autosave ref")
	if e := parse(f, args); e != nil {
		return e
	}
	if !core.ValidID(*id) {
		return errors.New("expected --id PROJECT")
	}
	if *auth && *github {
		return errors.New("choose one credential format")
	}
	if *status && (*changed || *prefix != "" || *ref != "" || *remote != "" || *auth || *github || *ca != "") {
		return errors.New("checkpoint --status takes only --id")
	}
	if *prefix != "" && (!*changed || *ref != "") || *changed && *ref != "" {
		return errors.New("use --if-changed with --approve-prefix instead of --approve-ref")
	}
	if *prefix != "" {
		if e := validatePrefix(*id, *remote, *prefix); e != nil {
			return e
		}
	} else if *remote != "" || *ref != "" || *auth || *github || *ca != "" {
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
		dir := filepath.Join(s.Root, "workflows", "checkpoints", p.ID)
		var previous autosave
		if *changed || *status {
			previous, e = readAutosave(dir)
			if e != nil {
				return e
			}
			if *status {
				return json.NewEncoder(out).Encode(previous)
			}
			if p.Phase == "stopped" {
				_, e = fmt.Fprintln(out, "skipped stopped project (not started)")
				return e
			}
		}
		if e = requireRunning(d, p); e != nil {
			return e
		}
		if *changed {
			raw, e := text(d, p.VM, "checkpoint-state")
			if e != nil {
				return fmt.Errorf("reading checkpoint-state from running guest (requires autosave-capable image): %w", e)
			}
			state, e := parseFingerprint(raw)
			if e != nil {
				return e
			}
			if state == previous.Fingerprint {
				return previous.unchanged(dir, out)
			}
		}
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
		var captured fingerprint
		var commit string
		if *changed || (*remote != "" && p.Network != "off") {
			captured, commit, e = bundleIdentity(q)
			if e != nil {
				return e
			}
		}
		if *changed {
			// The worktree can change after the fast probe. Record the verified
			// bundle's actual parent/tree, never the earlier observation.
			if captured == previous.Fingerprint {
				return previous.unchanged(dir, out)
			}
			next, e := previous.record(dir, captured, sum, *remote, *prefix, p.Network)
			if e != nil {
				return e
			}
			if next.Status == "strict-off" {
				_, e = fmt.Fprintln(out, "strict-off: local backup only; no publication queued")
				return e
			}
			*ref = next.Ref
		}
		if *remote == "" {
			_, e = fmt.Fprintln(out, "not published (local only)")
			return e
		}
		if p.Network == "off" {
			return errors.New("strict-off forbids checkpoint publication; local backup retained, no credential read or push attempted")
		}
		journal := receiptPath(dir, *ref)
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
		authorization := ""
		if *auth || *github {
			token, e := bearer(os.Stdin)
			if e != nil {
				return fmt.Errorf("publication not attempted: %w", e)
			}
			if *github {
				authorization = "Basic " + base64.StdEncoding.EncodeToString([]byte("x-access-token:"+token))
			} else {
				authorization = "Bearer " + token
			}
		}
		r := receipt{Commit: commit, Bundle: sum, URL: *remote, Ref: *ref, Status: "attempted-unconfirmed"}
		if e = writeJSON(journal, r); e != nil {
			return fmt.Errorf("no push attempted: %w", e)
		}
		if e = runGit(q, "https", *ca, authorization, nil, "push", "--no-verify", "--no-signed", "--porcelain", *remote, "refs/heads/checkpoint:"+*ref); e != nil {
			return fmt.Errorf("publication NOT confirmed (%w); check remote ref before any further action; receipt %s; local bundle retained", e, journal)
		}
		r.Status = "confirmed"
		if e = writeJSON(journal, r); e != nil {
			return fmt.Errorf("push acknowledged, could not record confirmation: %w", e)
		}
		_, e = fmt.Fprintf(out, "publication confirmed: %s %s\n", *remote, *ref)
		return e
	})
}
