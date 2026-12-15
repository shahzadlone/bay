package app

import (
	"errors"
	"fmt"
	"os"
	"os/signal"
	"strings"
	"syscall"
	"unsafe"
)

func ttyIO(file *os.File, request uintptr, arg unsafe.Pointer) error {
	_, _, errno := syscall.Syscall(syscall.SYS_IOCTL, file.Fd(), request, uintptr(arg))
	if errno != 0 {
		return errno
	}
	return nil
}

func (a *App) interactive(args []string) error {
	if len(args) != 0 {
		return errors.New("usage: bay -i | bay --interactive")
	}
	out, ok := a.Out.(*os.File)
	var saved syscall.Termios
	var size [4]uint16
	if !ok || a.In == nil || ttyIO(a.In, syscall.TCGETS, unsafe.Pointer(&saved)) != nil || ttyIO(out, syscall.TIOCGWINSZ, unsafe.Pointer(&size)) != nil {
		return errors.New("bay -i requires a terminal on stdin and stdout; use bay status instead")
	}

	var id, notice string
	for {
		rows, err := a.workspaceRows()
		if err != nil {
			return err
		}
		d := dashboard{rows: rows, notice: notice}
		for i := range rows {
			if rows[i].ID == id {
				d.selected = i
				break
			}
		}
		action, err := d.browse(a.In, out, saved)
		if err != nil || action == 'q' {
			return err
		}
		notice = ""
		if len(rows) != 0 {
			id = rows[d.selected].ID
		}
		// Refresh and attach both run with the original terminal settings and
		// no dashboard reader or signal handlers competing with the child.
		if action == 'y' {
			if err := a.open([]string{"--id", id}); err != nil {
				fmt.Fprintf(a.Err, "bay open %s: %+q\n", id, err.Error())
				notice = "Open failed; q to see error"
			}
		}
	}
}

type dashboard struct {
	rows          []workspaceRow
	selected, top int
	width, height int
	lines         []string
	start         []int // first display line of each project, plus an end sentinel
	confirm       bool
	notice        string
}

// browse consumes one byte at a time, never reading ahead into a future
// attachment. A short termios timeout lets us handle signals and resizing
// without a goroutine blocked on stdin after the dashboard exits.
func (d *dashboard) browse(in, out *os.File, saved syscall.Termios) (action byte, err error) {
	stop := make(chan os.Signal, 1)
	signal.Notify(stop, os.Interrupt, syscall.SIGTERM, syscall.SIGHUP, syscall.SIGQUIT, syscall.SIGTSTP)
	defer signal.Stop(stop)
	t := saved
	t.Lflag &^= syscall.ICANON | syscall.ECHO | syscall.ECHONL | syscall.IEXTEN | syscall.ISIG
	t.Iflag &^= syscall.IXON
	t.Cc[syscall.VMIN], t.Cc[syscall.VTIME] = 0, 1
	if err := ttyIO(in, syscall.TCSETS, unsafe.Pointer(&t)); err != nil {
		return 0, err
	}
	defer func() {
		_, leave := out.WriteString("\x1b[?1049l")
		err = errors.Join(err, leave, ttyIO(in, syscall.TCSETS, unsafe.Pointer(&saved)))
	}()
	if _, err := out.WriteString("\x1b[?1049h"); err != nil {
		return 0, err
	}
	var key [1]byte
	var escape byte
	redraw := true
	for {
		select {
		case <-stop:
			return 'q', nil
		default:
		}
		var size [4]uint16
		if err := ttyIO(out, syscall.TIOCGWINSZ, unsafe.Pointer(&size)); err != nil {
			return 0, err
		}
		h, w := int(size[0]), int(size[1])
		// PTYs may not have a configured window size.
		if h == 0 {
			h = 24
		}
		if w == 0 {
			w = 80
		}
		if h != d.height || w != d.width {
			d.layout(w, h)
			redraw = true
		}
		if redraw {
			if _, err := out.WriteString(d.frame()); err != nil {
				return 0, err
			}
			redraw = false
		}
		n, err := syscall.Read(int(in.Fd()), key[:])
		if err == syscall.EINTR {
			continue
		}
		if err != nil {
			return 0, err
		}
		if n == 0 {
			escape = 0
			continue
		}
		k := key[0]
		switch {
		case k == 27:
			escape = k
			continue
		case escape == 27 && (k == '[' || k == 'O'):
			escape = k
			continue
		case escape == '[' || escape == 'O':
			escape = 0
			switch k {
			case 'A':
				k = 'k'
			case 'B':
				k = 'j'
			default:
				continue
			}
		}
		escape = 0
		switch k {
		case 'q', 3, 4, 26, 28: // Ctrl-C, Ctrl-D, Ctrl-Z, Ctrl-\
			return 'q', nil
		case 'r':
			return 'r', nil
		case 'y':
			if d.confirm {
				return 'y', nil
			}
		}
		redraw = true
		d.notice = ""
		if d.confirm {
			d.confirm = false
			continue
		}
		if len(d.rows) == 0 || d.height < 3 || d.width < 12 {
			continue
		}
		switch k {
		case 'j':
			d.move(1)
		case 'k':
			d.move(-1)
		case '\r', '\n':
			d.confirm = true
		}
	}
}

// wrapDashboard breaks on spaces when possible, splitting long IDs only
// when necessary. IDs, phases and the host's Git labels use single-cell runes.
func wrapDashboard(lines []string, text string, width int) []string {
	for len(text) > width {
		cut, space, col := len(text), 0, 0
		for i, c := range text {
			if c == ' ' {
				space = i
			}
			if col == width {
				cut = i
				if space > 0 {
					cut = space
				}
				break
			}
			col++
		}
		if cut == len(text) {
			break
		}
		lines = append(lines, strings.TrimRight(text[:cut], " "))
		text = strings.TrimLeft(text[cut:], " ")
	}
	return append(lines, text)
}

func (d *dashboard) layout(width, height int) {
	d.width, d.height = width, height
	d.confirm = false
	if width < 12 || height < 3 {
		return
	}
	id, phase := 0, 0
	if width >= 50 {
		for i := range d.rows {
			id = min(width/3, max(id, len(d.rows[i].ID)))
			phase = max(phase, len(d.rows[i].Phase))
		}
	}
	d.lines = d.lines[:0]
	d.start = d.start[:0]
	for i := range d.rows {
		row := &d.rows[i]
		d.start = append(d.start, len(d.lines))
		text := fmt.Sprintf("%-*s  %-*s  %s", id, row.ID, phase, row.Phase, row.Git.String())
		d.lines = wrapDashboard(d.lines, text, width-2)
	}
	d.start = append(d.start, len(d.lines))
	d.top = 0
	if len(d.rows) != 0 {
		d.top = max(0, min(d.start[d.selected], d.start[d.selected+1]-(height-2)))
	}
}

func (d *dashboard) move(step int) {
	// If one project is taller than the viewport, scroll through its
	// remaining lines before jumping to another project.
	body := d.height - 2
	if step > 0 && d.start[d.selected+1] > d.top+body || step < 0 && d.start[d.selected] < d.top {
		d.top += step
		return
	}
	next := d.selected + step
	if next < 0 || next >= len(d.rows) {
		return
	}
	d.selected = next
	first, last := d.start[next], d.start[next+1]
	if step > 0 {
		d.top = max(d.top, min(first, last-body))
	} else {
		d.top = min(d.top, max(first, last-body))
	}
}

func (d *dashboard) frame() string {
	const clear = "\x1b[H\x1b[J"
	if d.width < 12 || d.height < 3 {
		return clear + "Resize or q"[:min(d.width, 11)]
	}
	if d.confirm {
		prompt := "Open " + d.rows[d.selected].ID + "? May boot. Existing tmux clients have shared input. [y/N]"
		lines := wrapDashboard(nil, prompt, d.width)
		if len(lines) <= d.height {
			return clear + strings.Join(lines, "\r\n")
		}
		d.confirm = false
		d.notice = "Resize to open"
	}
	var b strings.Builder
	b.WriteString(clear)
	if len(d.rows) == 0 {
		b.WriteString("Bay\r\nNo projects")
	} else {
		header := fmt.Sprintf("Bay  %d/%d", d.selected+1, len(d.rows))
		b.WriteString(header[:min(d.width, len(header))])
		for i := d.top; i < min(len(d.lines), d.top+d.height-2); i++ {
			if i >= d.start[d.selected] && i < d.start[d.selected+1] {
				b.WriteString("\r\n> ")
			} else {
				b.WriteString("\r\n  ")
			}
			b.WriteString(d.lines[i])
		}
	}
	help := "j/k or arrows move   Enter open   r refresh   q quit"
	if d.width < len(help) {
		help = "j/k move  r refresh  q quit  Enter open"
	}
	if d.width < len(help) {
		help = "j/k rq Enter"
	}
	if len(d.rows) == 0 {
		help = "r refresh  q quit"
	}
	if d.notice != "" {
		help = d.notice
	}
	fmt.Fprintf(&b, "\x1b[%d;1H%s", d.height, help[:min(len(help), d.width)])
	return b.String()
}
