package sessionmap

import (
	"fmt"
	"strconv"
	"strings"
	"unicode"
	"unicode/utf8"
)

type row struct {
	e     entry
	depth int
}
type view struct {
	tree                   *tree
	bindings               map[string]binding
	children               map[string][]entry
	expanded               map[string]bool
	phases                 map[string]string
	missing                map[string]bool
	fresh                  bool
	visible                []row
	cursor, offset         int
	query, notice, confirm string
	editing                bool
}

func newView(t *tree, b map[string]binding) *view {
	v := &view{tree: t, bindings: b, expanded: map[string]bool{}}
	v.childrenIndex()
	return v
}
func (v *view) refresh() {
	v.missing = nil
	for _, e := range v.tree.Entries {
		if e.Kind == "bay" {
			v.phases, _ = bayPhases()
			for _, candidate := range v.tree.Entries {
				if _, registered := v.phases[candidate.Bay]; candidate.Kind == "bay" && registered {
					var report struct {
						Version int      `json:"version"`
						Missing []string `json:"missing"`
					}
					if bayJSON(&report, "doctor") == nil && report.Version == 1 {
						v.missing = make(map[string]bool, len(report.Missing))
						for _, id := range report.Missing {
							v.missing[id] = true
						}
					}
					break
				}
			}
			return
		}
	}
}
func (v *view) status(e entry) string {
	switch e.Kind {
	case "bay":
		p := "unavailable"
		if v.phases != nil {
			p = v.phases[e.Bay]
			if p == "" {
				p = "not enrolled"
				if e.Digest != "" {
					p = "recipe-only (fresh)"
				}
			} else if v.missing[e.Bay] {
				p = "missing disk (registered)"
			}
		}
		return "BAY " + e.Bay + " · " + p
	case "local":
		if v.bindings[e.ID].local() {
			return "LOCAL UNCONFINED"
		}
		return "LOCAL UNCONFINED · unbound"
	default:
		return "GROUP"
	}
}
func (v *view) rows() []row {
	if v.visible != nil {
		return v.visible
	}
	rows := make([]row, 0)
	q := strings.ToLower(v.query)
	var visit func(string, int, bool)
	visit = func(parent string, depth int, matchedParent bool) {
		for _, e := range v.children[parent] {
			at := len(rows)
			matches := q == "" || matchedParent || strings.Contains(strings.ToLower(e.Name), q) || strings.Contains(strings.ToLower(e.Bay), q)
			rows = append(rows, row{e, depth})
			if e.Kind == "group" && (q != "" || v.expanded[e.ID]) {
				visit(e.ID, depth+1, matches)
			}
			if !matches && len(rows) == at+1 {
				rows = rows[:at]
			}
		}
	}
	visit("", 0, false)
	v.visible = rows
	return rows
}
func (v *view) homeFilter() { v.visible = nil; v.cursor = 0; v.offset = 0 }

// key returns an entry ID only when the selection is ready to replace this process.
func (v *view) key(k string) (id string, done bool) {
	if k == "interrupt" {
		return "", true
	}
	if v.confirm != "" {
		switch k {
		case "enter":
			if !v.fresh {
				return v.confirm, true
			}
		case "y":
			if v.fresh {
				return v.confirm, true
			}
		case "escape", "q", "n":
			v.confirm = ""
			v.fresh = false
		}
		return
	}
	if v.editing {
		switch k {
		case "enter":
			v.editing = false
		case "escape":
			v.editing = false
			v.query = ""
			v.homeFilter()
		case "backspace":
			_, size := utf8.DecodeLastRuneInString(v.query)
			v.query = v.query[:len(v.query)-size]
			v.homeFilter()
		default:
			r, n := utf8.DecodeRuneInString(k)
			if n == len(k) && unicode.IsPrint(r) && len(v.query)+n <= 256 {
				v.query += k
				v.homeFilter()
			}
		}
		return
	}
	v.notice = ""
	rows := v.rows()
	switch k {
	case "q":
		return "", true
	case "escape":
		if v.query != "" {
			v.query = ""
			v.homeFilter()
		}
	case "/":
		v.editing = true
	case "r":
		v.refresh()
	case "n":
		if len(rows) == 0 {
			return
		}
		e := rows[v.cursor].e
		switch {
		case e.Kind != "bay" || e.Digest == "":
			v.notice = "Fresh enrollment requires a Bay entry with a pinned recipe"
		case v.phases == nil:
			v.notice = "Bay registry unavailable; fresh enrollment blocked"
		case v.phases[e.Bay] != "":
			v.notice = "Already registered; repair or restore instead of enrolling"
		case !v.bindings[e.ID].Recipe.matches(e):
			v.notice = "Review local recipe and authorize it with bind-recipe"
		default:
			v.confirm, v.fresh = e.ID, true
		}
	case "up", "k":
		if v.cursor > 0 {
			v.cursor--
		}
	case "down", "j":
		if v.cursor+1 < len(rows) {
			v.cursor++
		}
	case "left", "h", "right", "l", "enter":
		if len(rows) == 0 {
			return
		}
		e := rows[v.cursor].e
		switch k {
		case "left", "h":
			if v.expanded[e.ID] && v.query == "" {
				delete(v.expanded, e.ID)
				v.visible = nil
			} else if e.Parent != "" {
				for i := v.cursor - 1; i >= 0; i-- {
					if rows[i].e.ID == e.Parent {
						v.cursor = i
						break
					}
				}
			}
		case "right", "l":
			if e.Kind == "group" {
				if !v.expanded[e.ID] && v.query == "" {
					v.expanded[e.ID] = true
					v.visible = nil
				} else if v.cursor+1 < len(rows) && rows[v.cursor+1].e.Parent == e.ID {
					v.cursor++
				}
			}
		case "enter":
			switch e.Kind {
			case "group":
				if v.query != "" {
					v.notice = "Clear the filter (Esc) to collapse groups"
				} else {
					v.expanded[e.ID] = !v.expanded[e.ID]
					v.visible = nil
				}
			case "local":
				if !v.bindings[e.ID].local() {
					v.notice = "No local authorization: use session-map bind"
				} else {
					v.confirm = e.ID
				}
			case "bay":
				return e.ID, true
			}
		}
	}
	return
}

// Cursor addressing rather than scrolling newlines keeps the last terminal row usable.
func (v *view) frame(height, width int) string {
	var b strings.Builder
	b.WriteString("\x1b[H\x1b[2J")
	line := func(y int, s string) {
		if y < 1 || y > height {
			return
		}
		fmt.Fprintf(&b, "\x1b[%d;1H", y)
		cells := 0
		for i, r := range s {
			cost := 1
			if r > 127 {
				cost = 2
			}
			if cells+cost >= width {
				s = s[:i]
				break
			}
			cells += cost
		}
		b.WriteString(s)
	}
	if height < 5 || width < 24 {
		line(1, "Resize terminal (min 24x5)")
		return b.String()
	}
	if v.confirm != "" {
		if v.fresh {
			e := v.tree.Entries[v.tree.index(v.confirm)]
			line(1, "FRESH ENROLLMENT - not a restore")
			line(2, "Bay: "+e.Bay)
			line(3, "Repo: "+e.Repo)
			line(4, "SHA256: "+e.Digest)
			line(height, "y: create NEW project   Esc: cancel")
			return b.String()
		}
		bind := v.bindings[v.confirm]
		line(1, "UNCONFINED LOCAL LAUNCH")
		line(2, "cwd: "+strconv.QuoteToASCII(bind.Dir))
		argv := make([]string, len(bind.Argv))
		for i, arg := range bind.Argv {
			argv[i] = strconv.QuoteToASCII(arg)
		}
		line(3, "argv: "+strings.Join(argv, " "))
		line(height, "Enter: launch   Esc: cancel")
		return b.String()
	}
	head := "Session Map"
	if v.query != "" || v.editing {
		head += "   /" + v.query
	}
	line(1, head)
	rows := v.rows()
	page := height - 3
	if v.cursor < v.offset {
		v.offset = v.cursor
	}
	if v.cursor >= v.offset+page {
		v.offset = v.cursor - page + 1
	}
	if len(rows) == 0 {
		line(2, "(no entries match)")
	}
	for i := v.offset; i < len(rows) && i < v.offset+page; i++ {
		r := rows[i]
		arrow := "  "
		if i == v.cursor {
			arrow = "> "
		}
		kind := v.status(r.e)
		switch r.e.Kind {
		case "group":
			kind = "[+]"
			if v.expanded[r.e.ID] || v.query != "" {
				kind = "[-]"
			}
		default:
			kind = "[" + kind + "]"
		}
		line(2+i-v.offset, arrow+strings.Repeat("  ", min(r.depth, 4))+kind+" "+r.e.Name)
	}
	if v.notice != "" {
		line(height-1, v.notice)
	} else if len(rows) > 0 {
		line(height-1, "ID "+rows[v.cursor].e.ID)
	}
	if v.editing {
		line(height, "Filter: type · Enter apply · Esc clear")
	} else {
		line(height, "↑↓ move · ←→ tree · / filter · Enter open · n fresh · r refresh · q quit")
	}
	return b.String()
}
