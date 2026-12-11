package sessionmap

import (
	"errors"
	"fmt"
	"io"
	"os"
	"os/signal"
	"syscall"
	"time"
	"unicode/utf8"
	"unsafe"
)

func ioctl(fd uintptr, req uintptr, p unsafe.Pointer) error {
	_, _, errno := syscall.Syscall(syscall.SYS_IOCTL, fd, req, uintptr(p))
	if errno != 0 {
		return errno
	}
	return nil
}

type screenSize struct{ rows, cols, x, y uint16 }

func terminalSize(fd uintptr) (int, int, error) {
	var sz screenSize
	err := ioctl(fd, syscall.TIOCGWINSZ, unsafe.Pointer(&sz))
	return int(sz.rows), int(sz.cols), err
}

// Decode complete keys, including split CSI/SS3 sequences. Bracketed paste
// payloads are never interpreted as navigation, launch confirmation, or argv.
type keys struct {
	esc, text     string
	paste         bool
	pasteEnd      int
	discard       bool
	controlString bool
	lastEsc       bool
}

func (d *keys) feed(c byte) string {
	if d.paste {
		const end = "\x1b[201~"
		if c == end[d.pasteEnd] {
			d.pasteEnd++
			if d.pasteEnd == len(end) {
				d.paste = false
				d.pasteEnd = 0
			}
		} else {
			d.pasteEnd = 0
			if c == end[0] {
				d.pasteEnd = 1
			}
		}
		return ""
	}
	if d.controlString {
		if c == 7 || d.lastEsc && c == '\\' {
			d.controlString = false
		}
		d.lastEsc = c == 27
		return ""
	}
	if d.discard {
		if c >= 0x40 && c <= 0x7e {
			d.discard = false
		}
		return ""
	}
	if d.esc != "" {
		switch d.esc {
		case "\x1b":
			switch c {
			case '[', 'O':
				d.esc += string(c)
			case ']', 'P', '^', '_':
				d.esc = ""
				d.controlString = true
				d.lastEsc = false
			default:
				d.esc = ""
			}
			return ""
		}
		if c == 27 {
			d.esc = "\x1b"
			return ""
		}
		if c >= 0x40 && c <= 0x7e {
			s := d.esc + string(c)
			d.esc = ""
			switch s {
			case "\x1b[A", "\x1bOA":
				return "up"
			case "\x1b[B", "\x1bOB":
				return "down"
			case "\x1b[C", "\x1bOC":
				return "right"
			case "\x1b[D", "\x1bOD":
				return "left"
			case "\x1b[200~":
				d.paste = true
			}
			return ""
		}
		if len(d.esc) >= 32 {
			d.discard = true
			d.esc = ""
		} else {
			d.esc += string(c)
		}
		return ""
	}
	if c < 128 {
		d.text = ""
		switch c {
		case 3:
			return "interrupt"
		case 27:
			d.esc = "\x1b"
			return ""
		case '\r', '\n':
			return "enter"
		case 8, 127:
			return "backspace"
		}
		if c >= 32 {
			return string(c)
		}
		return ""
	}
	d.text += string([]byte{c})
	if utf8.FullRuneInString(d.text) {
		s := d.text
		d.text = ""
		if utf8.ValidString(s) {
			return s
		}
	}
	return ""
}
func (d *keys) idle() string {
	if d.esc == "\x1b" {
		d.esc = ""
		return "escape"
	}
	return ""
}

type pollFD struct {
	fd              int32
	events, revents int16
}

func pollInput(fd uintptr, ms int) (bool, error) {
	p := pollFD{fd: int32(fd), events: 1}
	ts := syscall.NsecToTimespec(int64(ms) * int64(time.Millisecond))
	_, _, errno := syscall.Syscall6(syscall.SYS_PPOLL, uintptr(unsafe.Pointer(&p)), 1, uintptr(unsafe.Pointer(&ts)), 0, 0, 0)
	if errno != 0 {
		return false, errno
	}
	if p.revents&1 != 0 {
		return true, nil
	}
	if p.revents != 0 {
		return false, io.EOF
	}
	return false, nil
}
func pick(v *view, in, out *os.File) (string, error) {
	fd := in.Fd()
	of := out.Fd()
	h, w, err := terminalSize(of)
	if err != nil {
		return "", errors.New("interactive tree requires terminal output (use list for a pipe)")
	}
	var prev syscall.Termios
	if err = ioctl(fd, syscall.TCGETS, unsafe.Pointer(&prev)); err != nil {
		return "", errors.New("interactive tree requires terminal input")
	}
	v.refresh()
	signals := make(chan os.Signal, 8)
	signal.Notify(signals, syscall.SIGWINCH, syscall.SIGINT, syscall.SIGHUP, syscall.SIGTERM, syscall.SIGTSTP, syscall.SIGQUIT)
	defer signal.Stop(signals)
	raw := prev
	raw.Iflag &^= syscall.IGNBRK | syscall.BRKINT | syscall.PARMRK | syscall.ISTRIP | syscall.INLCR | syscall.IGNCR | syscall.ICRNL | syscall.IXON
	raw.Lflag &^= syscall.ECHO | syscall.ECHONL | syscall.ICANON | syscall.ISIG | syscall.IEXTEN
	raw.Cflag &^= syscall.CSIZE | syscall.PARENB
	raw.Cflag |= syscall.CS8
	raw.Cc[syscall.VMIN] = 1
	raw.Cc[syscall.VTIME] = 0
	if err = ioctl(fd, syscall.TCSETS, unsafe.Pointer(&raw)); err != nil {
		return "", err
	}
	defer ioctl(fd, syscall.TCSETS, unsafe.Pointer(&prev))
	defer out.WriteString("\x1b[?2004l\x1b[?25h\x1b[?1049l")
	if _, err = out.WriteString("\x1b[?1049h\x1b[?25l\x1b[?2004h"); err != nil {
		return "", err
	}
	d := keys{}
	dirty := true
	for {
		select {
		case sig := <-signals:
			if sig != syscall.SIGWINCH {
				return "", fmt.Errorf("picker interrupted: %s", sig)
			}
			h, w, err = terminalSize(of)
			if err != nil {
				return "", err
			}
			dirty = true
		default:
		}
		if dirty {
			if _, err = out.WriteString(v.frame(h, w)); err != nil {
				return "", err
			}
			dirty = false
		}
		ms := 150
		if d.esc == "\x1b" {
			ms = 65
		}
		ready, err := pollInput(fd, ms)
		if err == syscall.EINTR {
			continue
		}
		if err != nil {
			return "", err
		}
		var k string
		if ready {
			var buf [1]byte
			n, err := syscall.Read(int(fd), buf[:])
			if err == syscall.EINTR {
				continue
			}
			if err != nil {
				return "", err
			}
			if n == 0 {
				return "", io.EOF
			}
			k = d.feed(buf[0])
		} else {
			k = d.idle()
		}
		if k == "" {
			continue
		}
		if h < 5 || w < 24 {
			if k == "interrupt" || k == "q" {
				return "", nil
			}
			continue
		}
		if id, done := v.key(k); done {
			return id, nil
		}
		dirty = true
	}
}
