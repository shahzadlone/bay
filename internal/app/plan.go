package app

import (
	"bay.local/bay/internal/core"
	"bay.local/bay/internal/profile"
	"encoding/json"
	"errors"
	"fmt"
)

// projectPlan only reads the manifest and optional native state. No clone, start,
// mount, grant, profile activation or recovery attempt is a side effect of preview.
func (a *App) projectPlan(cmd string, args []string) error {
	fs := a.flags(cmd)
	fs.Bool("json", true, "versioned JSON")
	if e := fs.Parse(args); e != nil {
		return e
	}
	if fs.NArg() > 1 {
		return errors.New("expected at most one project ID")
	}
	id, e := a.resolve(fs.Arg(0))
	if e != nil {
		return e
	}
	return a.with(id, func(p *core.Project) error {
		enc := json.NewEncoder(a.Out)
		enc.SetIndent("", "  ")
		if cmd == "recipe" {
			if p.Parent != "" {
				return errors.New("worker is not a portable enrollment recipe")
			}
			args := p.Entry
			kind := p.EntryKind
			switch kind {
			case "omp", "pi":
				if len(args) > 0 {
					args = args[1:]
				}
			case "shell":
				if len(args) == 1 && args[0] == "/bin/sh" {
					args = nil
				}
			case "":
				if len(args) == 0 {
					kind = "none"
				} else {
					kind = "exec"
				}
			}
			r := Recipe{Version: 1, Repo: p.Repo, Commit: p.Revision, Image: p.Image, Profile: p.Profile, Network: p.Network, Entry: kind, Args: args, Cwd: p.Cwd, CPUs: p.CPUs, Memory: p.Memory, DiskGiB: p.DiskSizeGiB()}
			if r.Repo == "" {
				fmt.Fprintln(a.Err, "local-only source: to reconstruct this commit, supply its original Git bundle with --repo; recipe is not a backup")
			}
			return enc.Encode(r)
		}
		native, e := a.D.State(p.VM)
		if e != nil {
			return e
		}
		decision := "blocked"
		var reason string
		var target string
		if e = a.checkOwner(p); e != nil {
			reason = e.Error()
		} else {
			switch {
			case p.Phase == "stopping":
				reason = "finish interrupted stop first"
			case native == "missing":
				reason = "disk missing; restore a verified backup"
			case native == "running" && p.Phase == "running":
				decision = "attach_or_start_guest_entry"
			case native == "stopped" && (p.Phase == "stopped" || p.Phase == "running" || p.Phase == "starting"):
				decision = "cold_open"
			default:
				reason = "runtime and manifest require reconciliation"
			}
			if p.Profile != "" {
				target, e = profile.Resolve(a.S.Root, p.Profile)
				if e != nil && decision == "cold_open" {
					reason = e.Error()
					decision = "blocked"
				}
			}
		}
		return enc.Encode(map[string]any{"version": 1, "id": p.ID, "decision": decision, "reason": reason, "runtime": native, "phase": p.Phase, "guest_cwd": p.Cwd, "entry_kind": p.EntryKind, "entry_argv": p.Entry, "image": p.Image, "profile_selection": p.Profile, "applied_profile": p.Applied, "resolved_profile": target, "network": p.Network, "owner": p.Owner, "generation": p.Generation, "disk_gib": p.DiskSizeGiB()})
	})
}
