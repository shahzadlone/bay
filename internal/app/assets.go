package app

import (
	"bay.local/bay/internal/core"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"time"
)

const maxArchive = int64(8) << 30 // native adapter's maximum image size

func addImage(s *core.Store, src, expected string) (string, error) {
	f, e := os.Open(src)
	if e != nil {
		return "", e
	}
	defer f.Close()
	st, e := f.Stat()
	if e != nil {
		return "", e
	}
	if !st.Mode().IsRegular() || st.Size() == 0 || st.Size() > maxArchive {
		return "", errors.New("image must be a nonempty regular Docker-save image archive <=8 GiB")
	}
	dir := filepath.Join(s.Root, "images")
	if e = core.CheckSpace(dir, st.Size()); e != nil {
		return "", e
	}
	tmp, e := os.CreateTemp(dir, ".incoming-*")
	if e != nil {
		return "", e
	}
	defer os.Remove(tmp.Name())
	defer tmp.Close()
	h := sha256.New()
	n, e := io.Copy(io.MultiWriter(tmp, h), io.LimitReader(f, maxArchive+1))
	if e != nil {
		return "", e
	}
	if n != st.Size() {
		return "", errors.New("image size changed while importing")
	}
	digest := hex.EncodeToString(h.Sum(nil))
	if expected != "" && expected != digest {
		return "", errors.New("image SHA-256 mismatch")
	}
	if e = tmp.Sync(); e != nil {
		return "", e
	}
	if e = tmp.Chmod(0400); e != nil {
		return "", e
	}
	if e = tmp.Close(); e != nil {
		return "", e
	}
	target := filepath.Join(dir, digest+".tar")
	if e = os.Link(tmp.Name(), target); e != nil && !errors.Is(e, os.ErrExist) {
		return "", e
	}
	return digest, core.SyncDir(dir)
}
func cleanURL(value string) error {
	u, e := url.Parse(value)
	if e != nil || u.Scheme != "https" || u.Hostname() == "" || u.User != nil || u.RawQuery != "" || u.Fragment != "" || strings.ContainsAny(value, "\r\n\x00") {
		return errors.New("repo URL must be HTTPS without embedded credentials, query or fragment")
	}
	return nil
}

// The operator explicitly authorizes this enrollment fetch, never on attach or restore.
// Use an isolated HOME and disable global credentials, external transports and hooks.
func git(dir string, args ...string) (string, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Minute)
	defer cancel()
	c := exec.CommandContext(ctx, "/usr/bin/git", append([]string{"-c", "core.hooksPath=/dev/null", "-c", "protocol.allow=never", "-c", "protocol.https.allow=always", "-c", "credential.helper=", "-c", "http.followRedirects=false", "-c", "init.defaultBranch=main"}, args...)...)
	c.Dir = dir
	c.Env = []string{"PATH=/usr/bin:/bin", "LANG=C", "HOME=" + dir, "XDG_CONFIG_HOME=" + dir, "GIT_CONFIG_NOSYSTEM=1", "GIT_CONFIG_GLOBAL=/dev/null", "GIT_TERMINAL_PROMPT=0", "GIT_AUTHOR_NAME=Bay", "GIT_AUTHOR_EMAIL=fixture@bay.invalid", "GIT_COMMITTER_NAME=Bay", "GIT_COMMITTER_EMAIL=fixture@bay.invalid"}
	v, e := c.CombinedOutput()
	if e != nil {
		return "", fmt.Errorf("git %s: %w: %.800s", args[0], e, v)
	}
	return strings.TrimSpace(string(v)), nil
}
func seed(dir, source, expected string) (path, revision, remote string, err error) {
	if expected != "" {
		if _, e := hex.DecodeString(expected); e != nil || (len(expected) != 40 && len(expected) != 64) || expected != strings.ToLower(expected) {
			err = errors.New("commit must be an exact lowercase SHA-1 or SHA-256 object ID")
			return
		}
	}
	if source == "" {
		if _, err = git(dir, "init", "repo"); err != nil {
			return
		}
		if _, err = git(dir, "-C", "repo", "commit", "--allow-empty", "-m", "Initialize private Bay workspace"); err != nil {
			return
		}
	} else if filepath.IsAbs(source) {
		st, e := os.Stat(source)
		if e != nil || !st.Mode().IsRegular() {
			err = errors.New("local repo seed must be an absolute regular Git bundle file")
			return
		}
		path = source
	} else {
		if err = cleanURL(source); err != nil {
			return
		}
		remote = source
		if expected != "" {
			initArgs := []string{"init", "--bare"}
			if len(expected) == 64 {
				initArgs = append(initArgs, "--object-format=sha256")
			}
			initArgs = append(initArgs, "repo")
			if _, err = git(dir, initArgs...); err != nil {
				return
			}
			if _, err = git(dir, "-C", "repo", "fetch", "--no-tags", "--", source, expected); err != nil {
				return
			}
			if _, err = git(dir, "-C", "repo", "update-ref", "refs/heads/main", "FETCH_HEAD^{commit}"); err != nil {
				return
			}
		} else if _, err = git(dir, "clone", "--bare", "--single-branch", "--no-tags", "--", source, "repo"); err != nil {
			return
		}
	}
	if path == "" {
		path = filepath.Join(dir, "seed.bundle")
		if _, err = git(dir, "-C", "repo", "bundle", "create", path, "HEAD", "--branches"); err != nil {
			return
		}
	}
	refs, e := git(dir, "bundle", "list-heads", path, "HEAD")
	if e != nil {
		err = e
		return
	}
	parts := strings.Fields(refs)
	if len(parts) != 2 || parts[1] != "HEAD" || (len(parts[0]) != 40 && len(parts[0]) != 64) {
		err = errors.New("Git bundle must include exactly one HEAD")
		return
	}
	revision = parts[0]
	if expected != "" && revision != expected {
		err = fmt.Errorf("seed revision %s does not match requested %s", revision, expected)
	}
	return
}
