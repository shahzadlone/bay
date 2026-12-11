package app

import (
	"bay.local/bay/internal/core"
	"bytes"
	"encoding/json"
	"io"
	"math"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestBoundedGuestFeedbackAndCopyBudget(t *testing.T) {
	var buf inspectReply
	if _, e := io.Copy(&buf, strings.NewReader(strings.Repeat("x", 32769))); e == nil || buf.buf.Len() > 32768 {
		t.Fatal("untrusted inspect output not bounded", e)
	}
	if core.CheckSpace(t.TempDir(), math.MaxInt64) == nil {
		t.Fatal("impossible staging budget admitted")
	}
	if e := core.CheckSpace(t.TempDir(), 128); e != nil {
		t.Fatal(e)
	}
}
func TestRebuildRecipeIsNotAnAuthorityOrHistoryBackup(t *testing.T) {
	s, e := core.Open(filepath.Join(t.TempDir(), "state"))
	if e != nil {
		t.Fatal(e)
	}
	id := "plan"
	p := core.Project{Version: 1, ID: id, VM: "bay-test", Image: strings.Repeat("a", 64), Network: "off", Memory: 256, CPUs: 1, Phase: "retired", Owner: s.Owner(), Generation: 2, Binding: "/private/host/folder", EntryKind: "omp", Entry: []string{"omp", "--auto-approve"}, Conversation: "11111111-1111-1111-1111-111111111111", Repo: "https://example.com/source.git", Cwd: "/work/repo"}
	if e = s.Save(&p); e != nil {
		t.Fatal(e)
	}
	var b bytes.Buffer
	a := App{S: s, Out: &b, Err: io.Discard}
	if e = a.projectPlan("recipe", []string{id}); e != nil {
		t.Fatal(e)
	}
	var r Recipe
	if e = json.Unmarshal(b.Bytes(), &r); e != nil {
		t.Fatal(e)
	}
	if r.Entry != "omp" || len(r.Args) != 1 || r.Args[0] != "--auto-approve" || r.Repo != p.Repo {
		t.Fatal(r)
	}
	for _, s := range []string{p.Conversation, p.VM, p.Owner, p.Binding} {
		if strings.Contains(b.String(), s) {
			t.Fatal("leaked private machine or history data", s)
		}
	}
	if e = os.WriteFile(filepath.Join(s.Root, "projects", id+".swap"), []byte(`{"Old":"bay-test","New":"bay-other","Network":"typo","Ready":true}`), 0600); e != nil {
		t.Fatal(e)
	}
	p.Phase = "stopped"
	if e = a.finishSwap(&p); e == nil || p.VM != "bay-test" {
		t.Fatal("corrupt policy change promoted", p.VM, e)
	}
}
