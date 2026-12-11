package app

import (
	"os"
	"testing"
)

// Opt-in network test of the documented public Defra recipe. The implementation
// runs git with a fresh HOME, no credential helper and only HTTPS enabled.
func TestPublicPinnedRecipe(t *testing.T) {
	if os.Getenv("BAY_TEST_PUBLIC_DEFRA") != "1" {
		t.Skip("opt in with BAY_TEST_PUBLIC_DEFRA=1")
	}
	const url = "https://github.com/sourcenetwork/defradb.rs.git"
	const pin = "9ec3af48c07d655bb974ca1f13e332ce1df5bcb3"
	dir := t.TempDir()
	b, id, r, e := seed(dir, url, pin)
	if e != nil || id != pin || r != url {
		t.Fatal(id, r, e)
	}
	refs, e := git(dir, "bundle", "list-heads", b, "refs/heads/main")
	if e != nil || refs != pin+" refs/heads/main" {
		t.Fatal(refs, e)
	}
}
