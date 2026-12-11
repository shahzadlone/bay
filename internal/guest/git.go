package guest

import (
	"errors"
	"fmt"
	"io"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
)

const repo = "/work/repo"

var oid = regexp.MustCompile(`^([0-9a-f]{40}|[0-9a-f]{64})$`)

func cmd(dir string, env []string, name string, args ...string) *exec.Cmd {
	c := exec.Command(name, args...)
	c.Dir = dir
	c.Env = append(os.Environ(), env...)
	c.Stderr = os.Stderr
	return c
}
func output(c *exec.Cmd) (string, error) { b, e := c.Output(); return strings.TrimSpace(string(b)), e }
func git(args ...string) *exec.Cmd       { return cmd(repo, nil, "git", args...) }
func blob(in io.Reader, f *os.File) error {
	const max = 1 << 30
	n, e := io.Copy(f, io.LimitReader(in, max+1))
	if e == nil && n > max {
		e = errors.New("transfer exceeds 1 GiB")
	}
	if ce := f.Close(); e == nil {
		e = ce
	}
	return e
}
func selected(root string, paths []string) error {
	for _, s := range paths {
		if s == "" || s == "." || filepath.IsAbs(s) || filepath.Clean(s) != s {
			return errors.New("invalid selected file")
		}
		for _, part := range strings.Split(s, "/") {
			if part == ".." || strings.EqualFold(part, ".git") {
				return errors.New("unsafe selected file")
			}
		}
		p := filepath.Join(root, s)
		d, e := filepath.EvalSymlinks(filepath.Dir(p))
		if e != nil || d != filepath.Dir(p) {
			return errors.New("missing or symlinked parent")
		}
		st, e := os.Lstat(p)
		if e != nil && !os.IsNotExist(e) {
			return e
		}
		if e == nil && !st.Mode().IsRegular() && st.Mode()&os.ModeSymlink == 0 {
			return errors.New("selection must be a regular file, symlink or deletion")
		}
		c := cmd(root, nil, "git", "check-ignore", "--no-index", "-q", "--", "./"+s)
		e = c.Run()
		if x, ok := e.(*exec.ExitError); !ok || x.ExitCode() != 1 {
			return fmt.Errorf("ignored or invalid selection: %q", s)
		}
	}
	return nil
}
func initRepo(remote string) error {
	if remote != "" {
		u, e := url.Parse(remote)
		if e != nil || u.Scheme != "https" || u.Hostname() == "" || u.User != nil || u.RawQuery != "" || u.Fragment != "" {
			return errors.New("expected credential-free HTTPS remote")
		}
	}
	dir, e := os.MkdirTemp("/work", ".clone-")
	if e != nil {
		return e
	}
	defer os.RemoveAll(dir)
	f, e := os.Create(dir + "/bundle")
	if e != nil {
		return e
	}
	if e = blob(os.Stdin, f); e != nil {
		return e
	}
	dest := dir + "/repo"
	if e = cmd(dir, nil, "git", "clone", "--template=", "--", f.Name(), dest).Run(); e != nil {
		return e
	}
	if remote == "" {
		e = cmd(dest, nil, "git", "remote", "remove", "origin").Run()
	} else {
		e = cmd(dest, nil, "git", "remote", "set-url", "origin", remote).Run()
	}
	if e != nil {
		return e
	}
	if _, e = output(cmd(dest, nil, "git", "rev-parse", "--verify", "HEAD")); e != nil {
		return e
	}
	if _, e = os.Lstat(repo); !os.IsNotExist(e) {
		return errors.New("checkout already exists")
	}
	return os.Rename(dest, repo)
}
func transfer(action string, args []string) error {
	return transferAt(repo, action, args, os.Stdin, os.Stdout)
}
func transferAt(root, action string, args []string, in io.Reader, out io.Writer) error {
	d, e := os.MkdirTemp("", "bay-index-")
	if e != nil {
		return e
	}
	defer os.RemoveAll(d)
	env := []string{"GIT_INDEX_FILE=" + d + "/index", "GIT_LITERAL_PATHSPECS=1", "GIT_AUTHOR_NAME=Bay", "GIT_AUTHOR_EMAIL=bay@localhost", "GIT_COMMITTER_NAME=Bay", "GIT_COMMITTER_EMAIL=bay@localhost"}
	g := func(a ...string) *exec.Cmd { return cmd(root, env, "git", a...) }
	head, e := output(g("rev-parse", "--verify", "HEAD^{commit}"))
	if e != nil {
		return e
	}
	if e = g("read-tree", head).Run(); e != nil {
		return e
	}
	paths := args
	switch action {
	case "checkpoint", "checkpoint-state", "worker-patch":
		paths = []string{"."}
	case "worker-apply":
		if len(args) < 2 || !oid.MatchString(args[0]) || args[1] != "--" {
			return errors.New("worker-apply needs TREE -- [paths]")
		}
		paths = args[2:]
		fallthrough
	default:
		if e = selected(root, paths); e != nil {
			return e
		}
	}
	if len(paths) > 0 {
		if e = g(append([]string{"add", "-A", "--"}, paths...)...).Run(); e != nil {
			return e
		}
	}
	tree, e := output(g("write-tree"))
	if e != nil {
		return e
	}
	switch action {
	case "checkpoint-state":
		_, e = fmt.Fprintln(out, head, tree)
		return e
	case "worker-tree":
		_, e = fmt.Fprintln(out, tree)
		return e
	case "worker-apply":
		if tree != args[0] {
			return errors.New("worker base tree changed")
		}
		f, e := os.Create(d + "/patch")
		if e != nil {
			return e
		}
		if e = blob(in, f); e != nil {
			return e
		}
		// read-tree installs object identities, not stat data. Refresh matching
		// paths only; -q leaves unrelated dirty paths untouched and never stages them.
		if e = g("update-index", "-q", "--refresh").Run(); e != nil {
			return e
		}
		return g("apply", "--index", "--allow-empty", "--binary", "--", f.Name()).Run()
	case "worker-patch":
		if len(args) != 1 || !oid.MatchString(args[0]) {
			return errors.New("worker-patch needs full base oid")
		}
		c := g("diff", "--no-ext-diff", "--no-textconv", "--binary", "--full-index", "--no-renames", "--cached", args[0], "--")
		c.Stdout = out
		return c.Run()
	}
	a := []string{"commit-tree", tree, "-m", "Bay workspace"}
	if action == "checkpoint" {
		a = append(a, "-p", head)
	}
	commit, e := output(g(a...))
	if e != nil {
		return e
	}
	bare := d + "/bare"
	format, e := output(g("rev-parse", "--show-object-format"))
	if e != nil {
		return e
	}
	if e = cmd(d, nil, "git", "init", "--object-format="+format, "--bare", "--initial-branch=main", "--template=", bare).Run(); e != nil {
		return e
	}
	objects, e := output(g("rev-parse", "--path-format=absolute", "--git-path", "objects"))
	if e != nil {
		return e
	}
	bg := func(a ...string) *exec.Cmd {
		return cmd(bare, []string{"GIT_ALTERNATE_OBJECT_DIRECTORIES=" + objects}, "git", a...)
	}
	if e = bg("update-ref", "refs/heads/main", commit).Run(); e != nil {
		return e
	}
	c := bg("bundle", "create", "-", "HEAD", "refs/heads/main")
	c.Stdout = out
	return c.Run()
}
