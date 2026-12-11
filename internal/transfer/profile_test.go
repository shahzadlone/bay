package transfer

import (
	"bytes"
	"io"
	"maps"
	"path/filepath"
	"testing"

	"bay.local/bay/internal/profile"
)

func TestRestorePinsAppliedBytesWithoutFollowingChannel(t *testing.T) {
	src, ds := registry(t)
	dst, dd := registry(t)
	p := seedProject(t, src, ds, "research")
	bundle := []byte(`{"version":1,"files":[{"from":"vimrc","to":".vimrc","mode":"managed","text":"set number\n"}]}`)
	digest := hashBytes(bundle)
	if err := profile.Install(src.Root, digest, bytes.NewReader(bundle)); err != nil {
		t.Fatal(err)
	}
	p.Profile = "@daily"
	p.Applied = digest
	p.EntryKind = "pi"
	p.Entry = []string{"pi"}
	p.Conversation = "d1b8e675-877b-4731-ab74-c4e61c01129f"
	p.Conversations = map[string]string{"pi": p.Conversation, "omp": "24ee9406-7642-490c-8038-5b60b3978679"}
	p.EntryCwds = map[string]string{"pi": p.Cwd, "omp": "/work/repo/other"}
	if err := src.Save(p); err != nil {
		t.Fatal(err)
	}
	archive := filepath.Join(t.TempDir(), "p.bay")
	key := bytes.Repeat([]byte{3}, 32)
	if err := exportTo(src, ds, key, p.ID, archive, "", false); err != nil {
		t.Fatal(err)
	}
	if err := importFrom(dst, dd, key, archive, "restored", "", io.Discard); err != nil {
		t.Fatal(err)
	}
	restored, err := dst.Load("restored")
	if err != nil {
		t.Fatal(err)
	}
	if restored.Network != "off" || restored.Profile != digest || restored.Applied != digest {
		t.Fatalf("restore did not pin the applied offline environment: %+v", restored)
	}
	if restored.EntryKind != "pi" || restored.Conversation != p.Conversation || !maps.Equal(restored.Conversations, p.Conversations) || !maps.Equal(restored.EntryCwds, p.EntryCwds) {
		t.Fatalf("lost active or inactive native selection: %+v", restored)
	}
	stream, err := profile.OpenBundle(dst.Root, restored.Applied)
	if err != nil {
		t.Fatal(err)
	}
	defer stream.Close()
	got, err := io.ReadAll(stream)
	if err != nil || !bytes.Equal(got, bundle) {
		t.Fatalf("restored bundle differs: %v", err)
	}
	if _, err = profile.Resolve(dst.Root, "@daily"); err == nil {
		t.Fatal("source channel unexpectedly enrolled at destination")
	}
}
