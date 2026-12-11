package profile

import (
	"bytes"
	"encoding/json"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"testing"
)

func mapped(target, mode, text string) entry { return entry{mapping{"fixture", target, mode}, text} }
func artifact(t *testing.T, files ...entry) []byte {
	t.Helper()
	if files == nil {
		files = []entry{}
	}
	sort.Slice(files, func(i, j int) bool { return files[i].To < files[j].To })
	b := bundle{1, files}
	must(t, b.validate())
	raw, err := json.Marshal(b)
	must(t, err)
	return raw
}
func apply(t *testing.T, h string, raw []byte) {
	t.Helper()
	must(t, ApplyGuestDigest(bytes.NewReader(raw), h, digest(raw)))
}
func assertHead(t *testing.T, h string, raw []byte) {
	t.Helper()
	p, err := os.Readlink(filepath.Join(h, stateDir, "current"))
	must(t, err)
	if p != "generations/"+digest(raw) {
		t.Fatalf("wrong generation: %s", p)
	}
}

func TestUpdateRollbackAndFirstEnrollmentSeeds(t *testing.T) {
	h := t.TempDir()
	put(t, h, ".private", "unrelated")
	put(t, h, ".existing", "local first")
	one := artifact(t, mapped(".vimrc", "managed", "one"), mapped("dir/skill", "managed", "old skill"), mapped(".inputrc", "seed", "starter"), mapped(".existing", "seed", "starter"), mapped(".deleted", "seed", "once"))
	two := artifact(t, mapped(".vimrc", "managed", "two"), mapped("new/nested/skill", "managed", "new skill"), mapped(".inputrc", "seed", "different seed"))
	apply(t, h, one)
	assertText(t, h, ".existing", "local first")
	assertText(t, h, ".inputrc", "starter")
	assertText(t, h, "dir/skill", "old skill")
	put(t, h, ".inputrc", "my local settings")
	must(t, os.Remove(filepath.Join(h, ".deleted")))
	apply(t, h, two)
	assertHead(t, h, two)
	assertText(t, h, ".vimrc", "two")
	assertText(t, h, ".inputrc", "my local settings")
	absent(t, filepath.Join(h, "dir", "skill"))
	assertText(t, h, "new/nested/skill", "new skill")
	apply(t, h, one)
	assertHead(t, h, one)
	assertText(t, h, ".vimrc", "one")
	assertText(t, h, "dir/skill", "old skill")
	absent(t, filepath.Join(h, "new/nested/skill"))
	absent(t, filepath.Join(h, ".deleted"))
	assertText(t, h, ".inputrc", "my local settings")
	assertText(t, h, ".private", "unrelated")
}

func TestManagedToSeedAndBackRequiresResolvingPrivateData(t *testing.T) {
	h := t.TempDir()
	a := artifact(t, mapped("rc", "managed", "owned"))
	b := artifact(t, mapped("rc", "seed", "new default"))
	apply(t, h, a)
	apply(t, h, b)
	assertText(t, h, "rc", "new default")
	fi, err := os.Lstat(filepath.Join(h, "rc"))
	must(t, err)
	if !fi.Mode().IsRegular() {
		t.Fatal("seed remained a managed link")
	}
	put(t, h, "rc", "private change")
	if err := ApplyGuest(bytes.NewReader(a), h); err == nil {
		t.Fatal("rollback clobbered a private former seed")
	}
	assertHead(t, h, b)
	assertText(t, h, "rc", "private change")
	must(t, os.Rename(filepath.Join(h, "rc"), filepath.Join(h, "rc.private")))
	apply(t, h, a)
	assertText(t, h, "rc", "owned")
	assertText(t, h, "rc.private", "private change")
}

func TestConflictsPreflightAllTargets(t *testing.T) {
	for _, what := range []string{"removed-file", "replaced-link", "missing", "modified-bytes", "new-collision", "target-parent-link", "hardlink", "seed-link", "forged-managed"} {
		t.Run(what, func(t *testing.T) {
			h := t.TempDir()
			outside := t.TempDir()
			put(t, outside, "canary", "untouched")
			old := artifact(t, mapped(".a", "managed", "old"), mapped("stale", "managed", "leaving"))
			next := artifact(t, mapped(".a", "managed", "new"), mapped("fresh", "managed", "added"), mapped("nested/rc", "seed", "initial"))
			apply(t, h, old)
			p := filepath.Join(h, "stale")
			switch what {
			case "removed-file":
				must(t, os.Remove(p))
				put(t, h, "stale", "private edit")
			case "replaced-link":
				must(t, os.Remove(p))
				must(t, os.Symlink(filepath.Join(outside, "canary"), p))
			case "missing":
				must(t, os.Remove(p))
			case "modified-bytes":
				must(t, os.Chmod(p, 0600))
				put(t, h, "stale", "modified in place")
			case "new-collision":
				put(t, h, "fresh", "locally reserved")
			case "target-parent-link":
				must(t, os.Symlink(outside, filepath.Join(h, "nested")))
			case "hardlink":
				must(t, os.Link(filepath.Join(outside, "canary"), filepath.Join(h, "fresh")))
			case "seed-link":
				must(t, os.Mkdir(filepath.Join(h, "nested"), 0700))
				must(t, os.Symlink(filepath.Join(outside, "canary"), filepath.Join(h, "nested", "rc")))
			case "forged-managed":
				must(t, os.Symlink(managedLink("fresh"), filepath.Join(h, "fresh")))
			}
			if err := ApplyGuest(bytes.NewReader(next), h); err == nil {
				t.Fatal("unexpected activation")
			}
			assertHead(t, h, old)
			assertText(t, h, ".a", "old")
			assertText(t, outside, "canary", "untouched")
			absent(t, filepath.Join(outside, "rc"))
			absent(t, filepath.Join(h, stateDir, "pending"))
			if what == "removed-file" {
				assertText(t, h, "stale", "private edit")
			}
		})
	}
}

func TestTransportMismatchAndForgedStateDoNotWriteOutside(t *testing.T) {
	h := t.TempDir()
	outside := t.TempDir()
	raw := artifact(t, mapped("rc", "managed", "example"))
	if err := ApplyGuestDigest(bytes.NewReader(raw), h, strings.Repeat("0", 64)); err == nil {
		t.Fatal("wrong stream accepted")
	}
	absent(t, filepath.Join(h, stateDir))
	must(t, os.Symlink(outside, filepath.Join(h, stateDir)))
	if err := ApplyGuest(bytes.NewReader(raw), h); err == nil {
		t.Fatal("followed linked state dir")
	}
	absent(t, filepath.Join(outside, "generations"))
	absent(t, filepath.Join(h, "rc"))
}

func TestRecoverInterruptedActivation(t *testing.T) {
	// Simulate process loss at filesystem boundaries, not exceptions that
	// trigger cleanup. Reopen from disk just as a retrying guest helper does.
	for _, stop := range []string{"after-intent", "partial-links", "after-swap", "partial-cleanup", "seed-linked"} {
		t.Run(stop, func(t *testing.T) {
			home := t.TempDir()
			old := artifact(t, mapped("shared", "managed", "before"), mapped("stale", "managed", "removed"))
			next := artifact(t, mapped("shared", "managed", "after"), mapped("newfile", "managed", "added"), mapped("seed", "seed", "initial"))
			apply(t, home, old)
			h, err := absDir(home)
			must(t, err)
			s, err := lockedDir(h, stateDir)
			must(t, err)
			b, err := parseBundle(next, digest(next))
			must(t, err)
			must(t, stage(s, digest(next), next, b))
			tx, err := transition(h, s, digest(old), digest(next))
			must(t, err)
			must(t, tx.begin())
			switch stop {
			case "after-intent":
			case "partial-links":
				must(t, os.Symlink(managedLink("newfile"), filepath.Join(home, "newfile")))
			default:
				must(t, tx.activate())
				assertText(t, home, "shared", "after")
				if stop == "partial-cleanup" || stop == "seed-linked" {
					must(t, tx.removeOld("stale"))
				}
				if stop == "seed-linked" {
					n := "seed-" + payloadName("seed")
					must(t, replaceFile(s, n, []byte("initial"), 0600))
					must(t, os.Link(at(s, n), filepath.Join(home, "seed")))
				}
			}
			if stop == "after-intent" || stop == "partial-links" {
				assertText(t, home, "shared", "before")
			}
			must(t, s.Close())
			must(t, h.Close())
			apply(t, home, next)
			assertHead(t, home, next)
			assertText(t, home, "seed", "initial")
			assertText(t, home, "newfile", "added")
			assertText(t, home, "shared", "after")
			absent(t, filepath.Join(home, "stale"))
			absent(t, filepath.Join(home, stateDir, "pending"))
			put(t, home, "seed", "private")
			apply(t, home, old)
			apply(t, home, next)
			assertText(t, home, "seed", "private")
		})
	}
}
