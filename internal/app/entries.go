package app

import (
	"bay.local/bay/internal/core"
	"errors"
)

func nativeKind(kind string) bool { return kind == "omp" || kind == "pi" }
func nativeID(s string) bool {
	if len(s) != 36 {
		return false
	}
	for i := range len(s) {
		if i == 8 || i == 13 || i == 18 || i == 23 {
			if s[i] != '-' {
				return false
			}
		} else if c := s[i]; !(c >= '0' && c <= '9' || c >= 'a' && c <= 'f') {
			return false
		}
	}
	return true
}
func remember(p *core.Project) {
	if !nativeKind(p.EntryKind) {
		return
	}
	if nativeID(p.Conversation) {
		if p.Conversations == nil {
			p.Conversations = make(map[string]string)
		}
		p.Conversations[p.EntryKind] = p.Conversation
	}
	if validCwd(p.Cwd) {
		if p.EntryCwds == nil {
			p.EntryCwds = make(map[string]string)
		}
		p.EntryCwds[p.EntryKind] = p.Cwd
	}
}
func capture(p *core.Project, i info) {
	if !nativeKind(p.EntryKind) || !nativeID(i.Conversation) || !(i.Mode == p.EntryKind || i.Mode == "" && i.Live) {
		return
	}
	p.Conversation = i.Conversation
	if i.Live && validCwd(i.Cwd) {
		p.Cwd = i.Cwd
	}
	remember(p)
}
func chooseEntry(p *core.Project, kind string, argv []string, cwd, resume string) error {
	if cwd != "" && !validCwd(cwd) {
		return errors.New("invalid guest cwd")
	}
	if resume != "" && (!nativeKind(kind) || !nativeID(resume)) {
		return errors.New("--resume-id requires an omp or pi entry and an exact native UUID")
	}
	remember(p)
	if kind != p.EntryKind {
		p.Conversation = p.Conversations[kind]
		if v := p.EntryCwds[kind]; v != "" {
			p.Cwd = v
		}
	}
	p.EntryKind, p.Entry = kind, argv
	if resume != "" {
		p.Conversation = resume
	}
	if cwd != "" {
		p.Cwd = cwd
	}
	remember(p)
	return nil
}
