package app

import (
	"bay.local/bay/internal/core"
	"bay.local/bay/internal/policy"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
)

// The single local writer is the VM named by the project record. Never change that
// pointer until a restored replacement is stopped and the original remains stopped.
type swap struct {
	Old     string
	New     string
	Network string
	Ready   bool
}

func (a *App) setNetwork(p *core.Project, network string) error {
	if e := a.mutable(p); e != nil {
		return e
	}
	if network != "off" && network != "balanced" && network != "open" {
		return errors.New("unknown network policy")
	}
	state, e := a.state(p)
	if e != nil {
		return e
	}
	if state != "stopped" || p.Phase != "stopped" {
		return errors.New("stop the project before changing network policy")
	}
	if network == p.Network {
		return nil
	}
	next := *p
	next.Network = network
	next.Generation++
	next.VM, e = core.NewVM()
	if e != nil {
		return e
	}
	extra, e := policy.VMArgs(a.S.Root, &next)
	if e != nil {
		return e
	}
	if e = policy.Stop(a.S.Root, p); e != nil {
		return e
	}
	if e = a.D.LoadImage(p.Image); e != nil {
		return e
	}
	tmp, e := os.MkdirTemp(a.S.Root, ".policy-snapshot-*")
	if e != nil {
		return e
	}
	defer os.RemoveAll(tmp)
	snapshot := filepath.Join(tmp, "cold.msb")
	if e = a.D.Snapshot(p.VM, snapshot); e != nil {
		return e
	}
	intent := swap{p.VM, next.VM, network, false}
	save := func() error {
		b, e := json.Marshal(intent)
		if e != nil {
			return e
		}
		return core.AtomicWrite(a.swapPath(p), b, 0600)
	}
	if e = save(); e != nil {
		return e
	}
	if network == "balanced" {
		if e = policy.Start(a.S.Root, &next); e != nil {
			return e
		}
	}
	if e = a.D.Restore(&next, snapshot, extra); e != nil {
		_ = policy.Stop(a.S.Root, &next)
		return fmt.Errorf("old stopped workspace retained; bay repair %s: %w", p.ID, e)
	}
	if e = policy.Stop(a.S.Root, &next); e != nil {
		return e
	}
	st, e := a.D.State(next.VM)
	if e != nil || st != "stopped" {
		return fmt.Errorf("new policy candidate not confirmed stopped: state %s, error %v", st, e)
	}
	intent.Ready = true
	if e = save(); e != nil {
		return e
	}
	return a.finishSwap(p)
}
func (a *App) finishSwap(p *core.Project) error {
	file := a.swapPath(p)
	b, e := os.ReadFile(file)
	if e != nil {
		return e
	}
	var intent swap
	if e = json.Unmarshal(b, &intent); e != nil {
		return e
	}
	if p.Phase != "stopped" || (intent.Network != "off" && intent.Network != "balanced" && intent.Network != "open") {
		return errors.New("policy replacement needs a stopped project and a known network mode")
	}
	if !core.ValidID(intent.Old) || !core.ValidID(intent.New) || intent.Old == intent.New || (p.VM != intent.Old && p.VM != intent.New) {
		return errors.New("invalid network replacement intent")
	}
	all, e := a.S.List()
	if e != nil {
		return e
	}
	for _, other := range all {
		if other.ID != p.ID && (other.VM == intent.New || other.VM == intent.Old) {
			return errors.New("network intent names another registered project's disk; refusing repair")
		}
	}
	// A crash between starting the candidate broker and recording Ready must
	// not leave an orphan service behind. The candidate has no live caller.
	candidate := *p
	candidate.VM = intent.New
	if e = policy.Stop(a.S.Root, &candidate); e != nil {
		return e
	}
	if !intent.Ready {
		if p.VM != intent.Old {
			return errors.New("candidate not ready but old writer no longer selected")
		}
		if e = a.removeOwned(intent.New); e != nil {
			return e
		}
	} else {
		if p.VM == intent.Old {
			if st, e := a.D.State(intent.Old); e != nil || st != "stopped" {
				return errors.New("old writer must be confirmed stopped")
			}
			if st, e := a.D.State(intent.New); e != nil || st != "stopped" {
				return errors.New("candidate must be confirmed stopped")
			}
			p.Network = intent.Network
			p.VM = intent.New
			p.Generation++
			if e = a.S.Save(p); e != nil {
				return e
			}
		}
		if e = a.removeOwned(intent.Old); e != nil {
			return e
		}
	}
	if e = os.Remove(file); e != nil {
		return e
	}
	return core.SyncDir(filepath.Dir(file))
}
func (a *App) removeOwned(vm string) error {
	if err := policy.Forget(a.S.Root, vm); err != nil {
		return err
	}
	st, e := a.D.State(vm)
	if e != nil {
		return e
	}
	if st == "missing" {
		return nil
	}
	if st == "running" {
		if e = a.D.Stop(vm); e != nil {
			return e
		}
	}
	return a.D.Remove(vm)
}
