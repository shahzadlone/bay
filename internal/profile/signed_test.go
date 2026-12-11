package profile

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func command(t *testing.T, r string, args ...string) string {
	t.Helper()
	var out bytes.Buffer
	must(t, Run(r, args, &out))
	return strings.TrimSpace(out.String())
}
func refused(t *testing.T, r string, args ...string) {
	t.Helper()
	var out bytes.Buffer
	if err := Run(r, args, &out); err == nil {
		t.Fatalf("accepted unexpected %s", args[0])
	}
}
func identity(t *testing.T, r string) (string, string) {
	t.Helper()
	d := t.TempDir()
	must(t, os.Chmod(d, 0700))
	file := filepath.Join(d, "sign.pem")
	key := command(t, r, "keygen", "--out", file)
	if !digestRE.MatchString(key) {
		t.Fatal("keygen did not return public pin")
	}
	return file, key
}
func trust(t *testing.T, r, ch, key string, floor uint64) {
	t.Helper()
	command(t, r, "trust", "--channel", ch, "--public-key", key, "--min-seq", fmt.Sprint(floor))
}
func signedExport(t *testing.T, r, ch, key, id string) string {
	t.Helper()
	command(t, r, "sign", "--channel", ch, "--key-file", key, "--approve-scope", id)
	name := filepath.Join(t.TempDir(), "release.json")
	command(t, r, "export-release", "--channel", ch, "--out", name)
	return name
}
func importSigned(t *testing.T, r, ch, id, name string) {
	t.Helper()
	if got := command(t, r, "import-release", "--channel", ch, "--expect", id, "--approve-scope", name); got != id {
		t.Fatal("import returned wrong digest")
	}
}
func rejectsSigned(t *testing.T, r, ch, id, name string) {
	t.Helper()
	refused(t, r, "import-release", "--channel", ch, "--expect", id, "--approve-scope", name)
}

func TestSignedPinFollowAndExplicitRollback(t *testing.T) {
	owner, receiver, curated := t.TempDir(), t.TempDir(), t.TempDir()
	key, pub := identity(t, owner)
	trust(t, owner, "team", pub, 5)
	m := makeManifest(t, curated, mapping{"rc", ".vimrc", "managed"})
	put(t, curated, "rc", "v1\n")
	one, _ := reviewed(t, owner, "diff", "--channel", "team", m)
	refused(t, owner, "publish", "--channel", "team", "--approve-scope", one)
	refused(t, owner, "sign", "--channel", "team", "--key-file", key, one)
	first := signedExport(t, owner, "team", key, one)
	resolves(t, owner, "@team", one)
	// A transferred bundle conveys bytes, never trust, sequence state, or authority to publish.
	archive, err := OpenBundle(owner, one)
	must(t, err)
	must(t, Install(receiver, one, archive))
	must(t, archive.Close())
	resolves(t, receiver, one, one)
	rejectsSigned(t, receiver, "team", one, first)
	if _, err := Resolve(receiver, "@team"); err == nil {
		t.Fatal("backup created trusted channel")
	}
	trust(t, receiver, "team", pub, 5)
	out := command(t, receiver, "inspect-release", "--channel", "team", first)
	if !strings.Contains(out, "sequence 5") || !strings.Contains(out, "+ | v1") {
		t.Fatal("missing signed review")
	}
	refused(t, receiver, "import-release", "--channel", "team", "--expect", one, first)
	rejectsSigned(t, receiver, "team", strings.Repeat("0", 64), first)
	importSigned(t, receiver, "team", one, first)
	resolves(t, receiver, "@team", one)
	rejectsSigned(t, receiver, "team", one, first)
	put(t, curated, "rc", "v2\n")
	stagedBeforeRollback, _ := reviewed(t, receiver, "diff", "--channel", "team", m)
	two, _ := reviewed(t, owner, "diff", "--channel", "team", m)
	second := signedExport(t, owner, "team", key, two)
	importSigned(t, receiver, "team", two, second)
	resolves(t, receiver, "@team", two)
	resolves(t, receiver, one, one)
	rejectsSigned(t, receiver, "team", one, first)
	// An explicit rollback of content is a *new* signed decision, not replay of the old release.
	id, _ := reviewed(t, owner, "diff", "--channel", "team", one)
	rollback := signedExport(t, owner, "team", key, id)
	if got := command(t, receiver, "inspect-release", "--channel", "team", rollback); !strings.Contains(got, "sequence 7") {
		t.Fatal("rollback didn't advance sequence")
	}
	importSigned(t, receiver, "team", one, rollback)
	resolves(t, receiver, "@team", one)
	rejectsSigned(t, receiver, "team", two, second)
	// Even after approval of the same bytes, earlier packets cannot roll sequence back.
	rejectsSigned(t, receiver, "team", one, first)
	// Same base digest, different signed sequence: the old local review is stale too.
	refused(t, receiver, "sign", "--channel", "team", "--key-file", key, stagedBeforeRollback)
	trust(t, receiver, "team", pub, 5)
	refused(t, receiver, "trust", "--channel", "team", "--public-key", pub, "--min-seq", "1")
	refused(t, receiver, "trust", "--channel", "team", "--public-key", strings.Repeat("1", 64), "--min-seq", "5")
	for _, dir := range []string{owner, receiver, filepath.Dir(first)} {
		must(t, filepath.WalkDir(dir, func(path string, d fs.DirEntry, err error) error {
			if err != nil || d.IsDir() {
				return err
			}
			raw, err := os.ReadFile(path)
			if err == nil && bytes.Contains(raw, []byte("PRIVATE KEY")) {
				t.Fatalf("private key material exported in %s", d.Name())
			}
			return err
		}))
	}
}

func TestSignedTamperFloorAndSubstitution(t *testing.T) {
	r, h, src := t.TempDir(), t.TempDir(), t.TempDir()
	key, pub := identity(t, r)
	otherKey, otherPub := identity(t, r)
	trust(t, r, "stable", pub, 2)
	put(t, src, "rc", "owned")
	m := makeManifest(t, src, mapping{"rc", "rc", "managed"})
	id, _ := reviewed(t, r, "diff", "--channel", "stable", m)
	refused(t, r, "sign", "--channel", "stable", "--approve-scope", "--key-file", otherKey, id)
	releaseFile := signedExport(t, r, "stable", key, id)
	trust(t, h, "stable", pub, 2)
	trust(t, h, "different", pub, 2)
	rejectsSigned(t, h, "different", id, releaseFile)
	fresh := t.TempDir()
	trust(t, fresh, "stable", pub, 3)
	rejectsSigned(t, fresh, "stable", id, releaseFile)
	wrong := t.TempDir()
	trust(t, wrong, "stable", otherPub, 2)
	rejectsSigned(t, wrong, "stable", id, releaseFile)
	data, err := os.ReadFile(releaseFile)
	must(t, err)
	for name, change := range map[string]func(*release){
		"sequence": func(r *release) { r.Approval.Claim.Sequence++ }, "channel": func(r *release) { r.Approval.Claim.Channel = "different" }, "signer": func(r *release) { r.Approval.Claim.PublicKey = otherPub }, "type": func(r *release) { r.Approval.Claim.Type = "other" }, "digest": func(r *release) { r.Approval.Claim.Digest = strings.Repeat("0", 64) }, "signature": func(r *release) { r.Approval.Signature = strings.Repeat("0", 128) }, "contents": func(r *release) { r.Bundle = bytes.Replace(r.Bundle, []byte("owned"), []byte("changed"), 1) },
	} {
		t.Run(name, func(t *testing.T) {
			var v release
			must(t, json.Unmarshal(data, &v))
			change(&v)
			raw, err := json.Marshal(v)
			must(t, err)
			d := t.TempDir()
			put(t, d, "tampered", string(raw))
			rejectsSigned(t, h, "stable", id, filepath.Join(d, "tampered"))
			if _, err := Resolve(h, id); err == nil {
				t.Fatal("unverified release installed payload")
			}
		})
	}
	// Tampering with a previously accepted signature is also detected at follow resolution.
	importSigned(t, h, "stable", id, releaseFile)
	file := filepath.Join(h, "profiles", "channels", "stable")
	raw, err := os.ReadFile(file)
	must(t, err)
	var ch channel
	must(t, json.Unmarshal(raw, &ch))
	ch.Head.Signature = strings.Repeat("0", 128)
	raw, err = json.Marshal(&ch)
	must(t, err)
	must(t, os.WriteFile(file, raw, 0600))
	if _, err := Resolve(h, "@stable"); err == nil {
		t.Fatal("corrupt local channel signature ignored")
	}
}

func TestSigningIdentityIsolation(t *testing.T) {
	r, curated := t.TempDir(), t.TempDir()
	refused(t, r, "keygen", "--out", filepath.Join(r, "inside.pem"))
	key, pub := identity(t, r)
	refused(t, r, "keygen", "--out", key)
	trust(t, r, "dev", pub, 1)
	m := makeManifest(t, curated, mapping{"rc", "rc", "seed"})
	put(t, curated, "rc", "starter")
	id, _ := reviewed(t, r, "diff", "--channel", "dev", m)
	attempt := func(key string) error {
		return Run(r, []string{"sign", "--channel", "dev", "--approve-scope", "--key-file", key, id}, io.Discard)
	}
	must(t, os.Chmod(key, 0644))
	if err := attempt(key); err == nil {
		t.Fatal("read broad-access identity")
	}
	must(t, os.Chmod(key, 0600))
	hard := filepath.Join(filepath.Dir(key), "hard")
	must(t, os.Link(key, hard))
	if err := attempt(key); err == nil {
		t.Fatal("read multiply-linked identity")
	}
	must(t, os.Remove(hard))
	linked := filepath.Join(filepath.Dir(key), "link")
	must(t, os.Symlink(key, linked))
	if err := attempt(linked); err == nil {
		t.Fatal("read linked identity")
	}
	pemBytes, err := os.ReadFile(key)
	must(t, err)
	put(t, curated, "rc", string(pemBytes))
	var preview bytes.Buffer
	if err := Run(r, []string{"diff", "--channel", "dev", m}, &preview); err == nil || preview.Len() != 0 {
		t.Fatal("signing identity exposed by curated source")
	}
	must(t, attempt(key))
	resolves(t, r, "@dev", id)
}
