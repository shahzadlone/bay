package app

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"sync"
	"time"

	"bay.local/bay/internal/core"
	"bay.local/bay/internal/gitstate"
)

// The host binding is only a shortcut. Never run Git there or interpret guest
// paths, remote URLs or branch names as host commands or display strings.
type gitReport struct {
	gitstate.Snapshot
	Source     string `json:"source"`
	ObservedAt string `json:"observed_at,omitempty"`
}

func (g gitReport) String() string {
	if g.Source == "enrollment" {
		return "GitHub seed · status unknown"
	}
	prefix := ""
	if g.Source == "cached" {
		prefix = "last: "
	}
	if g.Kind == "none" {
		return prefix + "Not Git"
	}
	label := "Git"
	switch g.Kind {
	case "github":
		label = "GitHub"
	case "git":
	default:
		return "Git status unknown"
	}
	work := "clean"
	if g.Dirty > 0 {
		work = fmt.Sprintf("%d dirty", g.Dirty)
	}
	var tracking string
	switch g.Tracking {
	case "tracked":
		if g.Ahead == 0 && g.Behind == 0 {
			if g.Dirty == 0 {
				return prefix + label + " · clean, in sync (local ref)"
			}
			tracking = "0 ahead, 0 behind"
		} else {
			tracking = fmt.Sprintf("%d ahead, %d behind", g.Ahead, g.Behind)
		}
	case "no-upstream":
		tracking = "no upstream"
	case "detached":
		tracking = "detached HEAD"
	case "unborn":
		tracking = "no commits"
	default:
		tracking = "upstream unknown"
	}
	return prefix + label + " · " + work + " · " + tracking
}

func (a *App) probeGit(ctx context.Context, p *core.Project) gitReport {
	ctx, cancel := context.WithTimeout(ctx, 5*time.Second)
	defer cancel()
	s := gitstate.Probe(func(args ...string) ([]byte, error) {
		return a.D.Probe(ctx, p.VM, append([]string{guest, "exec", "--"}, args...))
	})
	if !s.Valid() || s.Kind == "unknown" {
		return unknownGit(p)
	}
	return gitReport{Snapshot: s, Source: "guest", ObservedAt: time.Now().UTC().Format(time.RFC3339)}
}

func unknownGit(p *core.Project) gitReport {
	if gitstate.IsGitHub(p.Repo) {
		return gitReport{Snapshot: gitstate.Snapshot{Kind: "github", Tracking: "unknown"}, Source: "enrollment"}
	}
	return gitReport{Snapshot: gitstate.Snapshot{Kind: "unknown"}, Source: "unknown"}
}

// A last observation is host-local metadata, not part of the project or its
// portable backup. Replacing the disk must invalidate even a clean observation.
type gitReceipt struct {
	VM         string    `json:"vm"`
	Generation uint64    `json:"generation"`
	Report     gitReport `json:"git"`
}

func (a *App) gitPath(p *core.Project) string {
	return filepath.Join(a.S.Root, "projects", p.ID+".git-state")
}

// Called with the project lock after enrollment or quiesce. A missing Git
// executable or a failed probe must never prevent shutdown or preserve a green badge.
func (a *App) rememberGit(p *core.Project) {
	g := a.probeGit(context.Background(), p)
	if g.Source == "guest" {
		g.Source = "cached"
		b, err := json.Marshal(gitReceipt{VM: p.VM, Generation: p.Generation, Report: g})
		if err == nil && core.AtomicWrite(a.gitPath(p), b, 0600) == nil {
			return
		}
	}
	_ = os.Remove(a.gitPath(p))
}

func (a *App) gitStatus(ctx context.Context, p *core.Project, runtime string) gitReport {
	if p.Phase == "running" && runtime == "running" && a.checkOwner(p) == nil {
		return a.probeGit(ctx, p)
	}
	if p.Phase == "stopped" && (runtime == "stopped" || runtime == "") {
		var r gitReceipt
		b, err := os.ReadFile(a.gitPath(p))
		if err == nil && json.Unmarshal(b, &r) == nil && r.VM == p.VM && r.Generation == p.Generation && r.Report.Source == "cached" && r.Report.Valid() {
			if _, err := time.Parse(time.RFC3339, r.Report.ObservedAt); err == nil {
				return r.Report
			}
		}
	}
	return unknownGit(p)
}

type workspaceRow struct {
	core.Project
	Git gitReport `json:"git"`
}

func (a *App) liveGit(ctx context.Context, p *core.Project, runtime string) gitReport {
	if runtime != "running" || ctx.Err() != nil {
		return unknownGit(p)
	}
	unlock, err := a.S.TryLock(p.ID)
	if err != nil {
		return unknownGit(p)
	}
	defer unlock()
	current, err := a.S.Load(p.ID)
	if err != nil || current.VM != p.VM || current.Generation != p.Generation || current.Phase != "running" {
		return unknownGit(p)
	}
	return a.gitStatus(ctx, current, runtime)
}

func (a *App) workspaceRows() ([]workspaceRow, error) {
	projects, err := a.S.List()
	if err != nil {
		return nil, err
	}
	rows := make([]workspaceRow, len(projects))
	var active []int
	for i := range projects {
		p := &projects[i]
		rows[i].Project = *p
		if p.Phase == "running" {
			active = append(active, i)
		} else {
			rows[i].Git = a.gitStatus(context.Background(), p, "")
		}
	}
	if len(active) == 0 {
		return rows, nil
	}
	// One runtime census, bounded fanout. Missing runtime evidence must not
	// prevent the operator from seeing the rest of the library.
	states, _ := a.D.List()
	ctx, cancel := context.WithTimeout(context.Background(), 8*time.Second)
	defer cancel()
	var wg sync.WaitGroup
	workers := min(4, len(active))
	for n := range workers {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for j := n; j < len(active); j += workers {
				i := active[j]
				p := &rows[i].Project
				rows[i].Git = a.liveGit(ctx, p, states[p.VM])
			}
		}()
	}
	wg.Wait()
	return rows, nil
}
