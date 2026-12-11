// Package core defines Bay's operator-owned local registry format.
package core

// An ID is a user-selected stable ASCII slug, never a path. VM is an independent random name.
type Project struct {
	Version       int               `json:"version"`
	ID            string            `json:"id"`
	VM            string            `json:"vm"`
	Image         string            `json:"image"`                 // hex sha256 of portable image archive
	Revision      string            `json:"revision,omitempty"`    // enrolled Git commit, not current HEAD
	Cwd           string            `json:"cwd,omitempty"`         // stable guest path underneath /work/repo
	Destination   string            `json:"destination,omitempty"` // retired writer handoff
	EntryKind     string            `json:"entry_kind,omitempty"`  // shell|exec|none|omp|pi
	Repo          string            `json:"repo,omitempty"`        // public https URL or locally imported Git bundle (no credentials)
	Binding       string            `json:"binding,omitempty"`     // local folder shortcut, never guest mount
	Network       string            `json:"network"`               // off, balanced, open
	Memory        int               `json:"memory_mib"`
	CPUs          int               `json:"cpus"`
	DiskGiB       int               `json:"disk_gib,omitempty"`      // immutable after enrollment; legacy zero means 2 GiB
	Entry         []string          `json:"entry"`                   // argv; empty means none
	Profile       string            `json:"profile,omitempty"`       // hex digest or @channel
	Applied       string            `json:"applied,omitempty"`       // last applied digest
	Conversation  string            `json:"conversation,omitempty"`  // selected active native session
	Conversations map[string]string `json:"conversations,omitempty"` // remembered native IDs by harness
	EntryCwds     map[string]string `json:"entry_cwds,omitempty"`    // remembered native working directories
	Phase         string            `json:"phase"`                   // creating, stopped, running, retired, importing, failed
	Owner         string            `json:"owner"`                   // local registry identity
	Generation    uint64            `json:"generation"`
	Parent        string            `json:"parent,omitempty"` // worker only
}

func ValidDiskGiB(n int) bool { return n == 2 || n == 4 || n == 8 }
func (p *Project) DiskSizeGiB() int {
	if p.DiskGiB == 0 {
		return 2
	}
	return p.DiskGiB
}
