package profile

import (
	"bytes"
	"encoding/json"
	"errors"
	"io"
	"os"
	"path/filepath"
	"strings"
	"syscall"
	"testing"
)

func must(t *testing.T, err error) {
	t.Helper()
	if err != nil {
		t.Fatal(err)
	}
}
func put(t *testing.T, dir, name, text string) {
	t.Helper()
	n := filepath.Join(dir, name)
	must(t, os.MkdirAll(filepath.Dir(n), 0700))
	must(t, os.WriteFile(n, []byte(text), 0600))
}
func assertText(t *testing.T, dir, name, text string) {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(dir, name))
	must(t, err)
	if string(data) != text {
		t.Fatalf("%s: got %q, want %q", name, data, text)
	}
}
func absent(t *testing.T, name string) {
	t.Helper()
	if _, err := os.Lstat(name); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("expected missing %s, got %v", name, err)
	}
}
func makeManifest(t *testing.T, dir string, files ...mapping) string {
	t.Helper()
	b, err := json.Marshal(manifest{1, files})
	must(t, err)
	put(t, dir, "profile.json", string(b))
	return filepath.Join(dir, "profile.json")
}
func reviewed(t *testing.T, root string, args ...string) (string, string) {
	t.Helper()
	var out bytes.Buffer
	must(t, Run(root, args, &out))
	lines := strings.Split(strings.TrimSuffix(out.String(), "\n"), "\n")
	id := strings.TrimPrefix(lines[len(lines)-1], "digest ")
	if !digestRE.MatchString(id) {
		t.Fatal("missing digest in review")
	}
	return id, out.String()
}
func publish(t *testing.T, r, ch, id string) {
	t.Helper()
	must(t, Run(r, []string{"publish", "--channel", ch, "--approve-scope", id}, io.Discard))
}
func resolves(t *testing.T, root, ref, want string) {
	t.Helper()
	got, err := Resolve(root, ref)
	must(t, err)
	if got != want {
		t.Fatalf("%s resolved to %s, want %s", ref, got, want)
	}
}

func TestReviewPinFollowRollbackAndArchive(t *testing.T) {
	r, src := t.TempDir(), t.TempDir()
	m := makeManifest(t, src, mapping{"vimrc", ".vimrc", "managed"})
	put(t, src, "vimrc", "set number\n")
	put(t, src, "not-allowlisted", "api_key = never-print-this\n")
	one, review := reviewed(t, r, "diff", "--channel", "stable", m)
	if !strings.Contains(review, "+ | set number") || strings.Contains(review, "never-print-this") {
		t.Fatal(review)
	}
	if _, err := Resolve(r, one); err == nil {
		t.Fatal("unpublished candidate resolved")
	}
	if err := Run(r, []string{"publish", "--channel", "stable", one}, io.Discard); err == nil {
		t.Fatal("new mapping needs scope approval")
	}
	put(t, src, "vimrc", "set nonumber\n") // edit after diff, before publish
	publish(t, r, "stable", one)
	resolves(t, r, "@stable", one)
	two, review := reviewed(t, r, "diff", "--channel", "stable", m)
	if one == two || !strings.Contains(review, "- | set number") || !strings.Contains(review, "+ | set nonumber") {
		t.Fatal(review)
	}
	must(t, Run(r, []string{"publish", "--channel", "stable", two}, io.Discard))
	resolves(t, r, "@stable", two)
	resolves(t, r, one, one)
	if err := Run(r, []string{"publish", "--channel", "stable", one}, io.Discard); err == nil {
		t.Fatal("stale review published")
	}
	id, _ := reviewed(t, r, "diff", "--channel", "stable", one)
	publish(t, r, "stable", id)
	resolves(t, r, "@stable", one)

	reader, err := OpenBundle(r, one)
	must(t, err)
	defer reader.Close()
	filename := filepath.Join(r, "profiles", "bundles", one)
	must(t, os.Chmod(filename, 0600))
	must(t, os.WriteFile(filename, []byte("tampered"), 0600))
	if _, err := OpenBundle(r, one); err == nil {
		t.Fatal("tampered pin accepted")
	}
	if _, err := Resolve(r, "@stable"); err == nil {
		t.Fatal("channel ignored changed bytes")
	}
	restored := t.TempDir()
	must(t, Install(restored, one, reader))
	resolves(t, restored, one, one)
	if _, err := Resolve(restored, "@stable"); err == nil {
		t.Fatal("archive created channel")
	}
	f, err := OpenBundle(restored, one)
	must(t, err)
	defer f.Close()
	h := t.TempDir()
	must(t, ApplyGuestDigest(f, h, one))
	assertText(t, h, ".vimrc", "set number\n")
}

func TestExplicitFileImportKeepsOtherTargets(t *testing.T) {
	r, src := t.TempDir(), t.TempDir()
	put(t, src, "rc", "first\n")
	m := makeManifest(t, src, mapping{"rc", ".inputrc", "managed"})
	id, _ := reviewed(t, r, "diff", "--channel", "daily", m)
	publish(t, r, "daily", id)
	other := t.TempDir()
	put(t, other, "vimrc", "second\n")
	next, review := reviewed(t, r, "diff-file", "--channel", "daily", "--mode", "seed", "--to", ".vimrc", filepath.Join(other, "vimrc"))
	if strings.Contains(review, other) || strings.Contains(review, "first\n") {
		t.Fatal("import disclosed unrelated path or file")
	}
	must(t, os.RemoveAll(other))
	publish(t, r, "daily", next)
	f, err := OpenBundle(r, next)
	must(t, err)
	defer f.Close()
	h := t.TempDir()
	must(t, ApplyGuest(f, h))
	assertText(t, h, ".inputrc", "first\n")
	assertText(t, h, ".vimrc", "second\n")
}

func TestRejectUnsafeSourceWithoutPreviewOrPublication(t *testing.T) {
	const secret = "synthetic_DO_NOT_DISCLOSE_345678901"
	type setup func(*testing.T, string, string)
	cases := map[string]struct {
		from, to string
		setup    setup
	}{
		"traversal": {"../canary", ".vimrc", nil}, "absolute": {"/etc/hostname", ".vimrc", nil}, "target-traversal": {"safe", "../out", nil}, "reserved": {"safe", ".bay-profile/current", nil}, "keypath": {".ssh/id_ed25519", ".vimrc", nil},
		"hardlink":    {"unsafe", ".vimrc", func(t *testing.T, s, x string) { must(t, os.Link(x, filepath.Join(s, "unsafe"))) }},
		"link":        {"unsafe", ".vimrc", func(t *testing.T, s, x string) { must(t, os.Symlink(x, filepath.Join(s, "unsafe"))) }},
		"link-parent": {"dir/canary", ".vimrc", func(t *testing.T, s, x string) { must(t, os.Symlink(filepath.Dir(x), filepath.Join(s, "dir"))) }},
		"fifo":        {"pipe", ".vimrc", func(t *testing.T, s, _ string) { must(t, syscall.Mkfifo(filepath.Join(s, "pipe"), 0600)) }},
		"unsafe-mode": {"safe", ".vimrc", func(t *testing.T, s, _ string) { must(t, os.Chmod(filepath.Join(s, "safe"), 0666)) }},
		"writable-directory": {"shared/rc", ".vimrc", func(t *testing.T, s, _ string) {
			put(t, s, "shared/rc", "sample")
			must(t, os.Chmod(filepath.Join(s, "shared"), 0777))
		}},
		"token-in-name": {"sk-syntheticTestValue12345", ".vimrc", func(t *testing.T, s, _ string) { put(t, s, "sk-syntheticTestValue12345", "sample") }},
		"embedded-key":  {"safe", ".vimrc", func(t *testing.T, s, _ string) { put(t, s, "safe", `{"api_key":"`+secret+`"}`) }},
		"control":       {"safe", ".vimrc", func(t *testing.T, s, _ string) { put(t, s, "safe", "\x1b[2J"+secret) }},
	}
	for label, c := range cases {
		t.Run(label, func(t *testing.T) {
			r, s, outside := t.TempDir(), t.TempDir(), t.TempDir()
			put(t, s, "safe", "ordinary text")
			put(t, outside, "canary", secret)
			if c.setup != nil {
				c.setup(t, s, filepath.Join(outside, "canary"))
			}
			m := makeManifest(t, s, mapping{c.from, c.to, "managed"})
			var out bytes.Buffer
			err := Run(r, []string{"diff", "--channel", "stable", m}, &out)
			if err == nil || strings.Contains(err.Error(), secret) || out.Len() != 0 {
				t.Fatalf("unsafe file reviewed or diagnostic leaked contents: %v", err)
			}
			absent(t, filepath.Join(r, "profiles", "candidates"))
			if _, err := Resolve(r, "@stable"); err == nil {
				t.Fatal("unsafe source published")
			}
		})
	}
}

func TestRejectAmbiguousManifestsAndUntrustedArchives(t *testing.T) {
	d := t.TempDir()
	r := t.TempDir()
	put(t, d, "rc", "bytes\n")
	for _, text := range []string{`{"version":1,"Version":1,"files":[]}`, `{"version":1,"files":[],"files":[]}`, `{"version":1,"files":[],"hook":"run"}`, `{"version":1,"files":[{"from":"rc","from":"rc","to":".a","mode":"seed"}]}`, `{"version":1,"files":[{"from":"rc","to":".a","mode":"seed"},{"from":"rc","to":".a/sub","mode":"managed"}]}`} {
		put(t, d, "profile.json", text)
		if err := Run(r, []string{"diff", "--channel", "x", filepath.Join(d, "profile.json")}, io.Discard); err == nil {
			t.Fatal("accepted ambiguous manifest", text)
		}
	}
	for _, text := range []string{`{"version":1,"files":[]} `, `{"version":1,"files":[],"version":1}`, `{"version":1,"files":[{"from":"x","to":"../x","mode":"managed","text":"abc"}]}`, `{"version":1,"files":[{"from":"x","to":"y","mode":"seed","text":"API_KEY=synthetic"}]}`} {
		id := digest([]byte(text))
		if err := Install(r, id, strings.NewReader(text)); err == nil {
			t.Fatal("accepted untrusted archived bytes")
		}
		absent(t, filepath.Join(r, "profiles", "bundles", id))
	}
	if err := Install(r, strings.Repeat("a", 64), strings.NewReader(`{"version":1,"files":[]}`)); err == nil {
		t.Fatal("digest mismatch accepted")
	}
}
