// Package gitstate summarizes a checkout without fetching or retaining repo data.
package gitstate

import (
	"bytes"
	"net/url"
	"strconv"
	"strings"
)

type Snapshot struct {
	Kind     string `json:"kind"`
	Dirty    int    `json:"dirty"`
	Tracking string `json:"tracking"`
	Ahead    int    `json:"ahead"`
	Behind   int    `json:"behind"`
}

func (s Snapshot) Valid() bool {
	switch s.Kind {
	case "none", "unknown":
		return s == (Snapshot{Kind: s.Kind})
	case "git", "github":
		if s.Dirty < 0 {
			return false
		}
		switch s.Tracking {
		case "tracked":
			return s.Ahead >= 0 && s.Behind >= 0
		case "no-upstream", "detached", "unborn", "unknown":
			return s.Ahead == 0 && s.Behind == 0
		}
	}
	return false
}

// IsGitHub matches GitHub's public hosts in Git URLs and scp-style remotes.
func IsGitHub(remote string) bool {
	var host string
	if strings.Contains(remote, "://") {
		u, err := url.Parse(remote)
		if err != nil || strings.Trim(u.Path, "/") == "" {
			return false
		}
		switch u.Scheme {
		case "http", "https", "git", "ssh", "git+ssh", "ssh+git":
		default:
			return false
		}
		host = u.Hostname()
	} else {
		addr, path, ok := strings.Cut(remote, ":")
		if !ok || strings.ContainsAny(addr, "/\\ \t\r\n") || strings.Trim(path, "/") == "" {
			return false
		}
		_, host, ok = strings.Cut(addr, "@")
		if !ok {
			host = addr
		}
	}
	host = strings.TrimSuffix(host, ".")
	return strings.EqualFold(host, "github.com") || strings.EqualFold(host, "ssh.github.com")
}

// Run once in the guest. Refuse external filters and populated submodules
// rather than run repo-controlled commands or silently ignore nested changes.
// ls-files quotes unusual paths; don't try to interpret C escapes in the shell.
const script = `
set -e
if [ ! -e .git ] && [ ! -L .git ]; then
    printf none
    exit 0
fi
export GIT_OPTIONAL_LOCKS=0 GIT_NO_LAZY_FETCH=1 GIT_ALLOW_PROTOCOL= GIT_TERMINAL_PROMPT=0
ro() { git -c core.hooksPath=/dev/null -c core.fsmonitor=false "$@"; }
if ro config --get-regexp '^filter\..*\.(clean|process)$' >/dev/null; then
    exit 1
else
    [ "$?" = 1 ] || exit 1
fi
ro ls-files --stage | grep '^160000 ' | while IFS= read -r entry; do
    path=${entry#*	}
    case "$path" in \"*) exit 1 ;; esac
    [ ! -e "$path/.git" ] || exit 1
done
ro status --porcelain=v2 -z --branch --ahead-behind --untracked-files=all --renames --ignore-submodules=dirty
printf '\0'
ro rev-parse --is-shallow-repository
ro config -z --get-regexp '^(remote\..*\.(url|pushurl)|branch\..*\.remote)$' || [ "$?" = 1 ]
printf '\0'
`

// Probe runs at the workspace root. Only Git's local knowledge of the current
// branch's remote upstream is used; other branches and stashes aren't counted.
func Probe(run func(args ...string) ([]byte, error)) Snapshot {
	data, err := run("/bin/sh", "-c", script)
	unknown := Snapshot{Kind: "unknown"}
	if err != nil {
		return unknown
	}
	if bytes.Equal(data, []byte("none")) {
		return Snapshot{Kind: "none"}
	}
	status, rest, ok := bytes.Cut(data, []byte{0, 0})
	if !ok {
		return unknown
	}
	s := Snapshot{Kind: "git"}
	head, ok := parseStatus(status, &s)
	if !ok {
		return unknown
	}
	shallow, config, ok := bytes.Cut(rest, []byte{'\n'})
	if !ok || (string(shallow) != "true" && string(shallow) != "false") {
		return unknown
	}
	var remote string
	branchKey := "branch." + head + ".remote"
	for !bytes.Equal(config, []byte{0}) {
		var field []byte
		field, config, ok = bytes.Cut(config, []byte{0})
		if !ok {
			return unknown
		}
		key, value, _ := strings.Cut(string(field), "\n")
		if key == branchKey {
			remote = value
		} else if strings.HasPrefix(key, "remote.") && IsGitHub(value) {
			s.Kind = "github"
		}
	}
	if s.Tracking == "tracked" && (remote == "" || remote == "." || string(shallow) == "true") {
		s.Tracking, s.Ahead, s.Behind = "unknown", 0, 0
	}
	return s
}

func parseStatus(status []byte, s *Snapshot) (string, bool) {
	var head, oid string
	var upstream, counts, renameSource bool
	// Git emits one record per changed path, except a staged deletion
	// recreated in the worktree can also occur in the untracked section.
	var deleted map[string]bool
	for record := range bytes.SplitSeq(status, []byte{0}) {
		if renameSource {
			renameSource = false
			continue
		}
		if len(record) < 3 || record[1] != ' ' {
			return "", false
		}
		switch record[0] {
		case '#':
			key, value, _ := strings.Cut(string(record[2:]), " ")
			switch key {
			case "branch.oid":
				oid = value
			case "branch.head":
				head = value
			case "branch.upstream":
				upstream = value != ""
			case "branch.ab":
				a, b, ok := strings.Cut(value, " -")
				ahead, errA := strconv.Atoi(strings.TrimPrefix(a, "+"))
				behind, errB := strconv.Atoi(b)
				counts = ok && strings.HasPrefix(a, "+") && errA == nil && errB == nil && ahead >= 0 && behind >= 0
				if counts {
					s.Ahead, s.Behind = ahead, behind
				}
			}
			continue
		case '1':
			if record[2] == 'D' {
				path := record
				for range 8 {
					_, path, _ = bytes.Cut(path, []byte{' '})
				}
				if deleted == nil {
					deleted = make(map[string]bool)
				}
				deleted[string(path)] = true
			}
		case '2':
			renameSource = true
		case 'u':
		case '?':
			if deleted[string(record[2:])] {
				continue
			}
		default:
			return "", false
		}
		s.Dirty++
	}
	if renameSource || head == "" || oid == "" {
		return "", false
	}
	switch {
	case oid == "(initial)":
		s.Tracking = "unborn"
	case head == "(detached)":
		s.Tracking = "detached"
	case !upstream:
		s.Tracking = "no-upstream"
	case !counts:
		s.Tracking = "unknown"
	default:
		s.Tracking = "tracked"
	}
	return head, s.Valid()
}
