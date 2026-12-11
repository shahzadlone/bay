package policy

import (
	"errors"
	"io"
	"net"
	"os"
	"syscall"
	"time"
	"unsafe"
)

// Linux UAPI <linux/vm_sockets.h>, sockaddr_vm. No caller-controlled host CID, port or socket path.
func connectHost() (*os.File, error) {
	const afVsock = 40
	fd, e := syscall.Socket(afVsock, syscall.SOCK_STREAM|syscall.SOCK_CLOEXEC, 0)
	if e != nil {
		return nil, e
	}
	a := struct {
		Family, Reserved uint16
		Port, CID        uint32
		Zero             [4]byte
	}{Family: afVsock, Port: relayPort, CID: 2}
	timeout := syscall.Timeval{Sec: 5}
	if e = syscall.SetsockoptTimeval(fd, syscall.SOL_SOCKET, syscall.SO_SNDTIMEO, &timeout); e != nil {
		syscall.Close(fd)
		return nil, e
	}
	_, _, errno := syscall.Syscall(syscall.SYS_CONNECT, uintptr(fd), uintptr(unsafe.Pointer(&a)), unsafe.Sizeof(a))
	if errno != 0 {
		syscall.Close(fd)
		return nil, errno
	}
	if e = syscall.SetNonblock(fd, true); e != nil {
		syscall.Close(fd)
		return nil, e
	}
	return os.NewFile(uintptr(fd), "broker-vsock"), nil
}

// GuestRelay exposes a fixed local HTTP transport, not a host management interface.
func GuestRelay(args []string) error {
	if len(args) != 0 {
		return errors.New("relay accepts no arguments")
	}
	ln, e := net.ListenTCP("tcp4", &net.TCPAddr{IP: net.IPv4(127, 0, 0, 1), Port: relayPort})
	if e != nil {
		return e
	}
	defer ln.Close()
	slots := make(chan struct{}, 32)
	for {
		client, e := ln.AcceptTCP()
		if e != nil {
			return e
		}
		select {
		case slots <- struct{}{}:
			go func() {
				defer func() { <-slots }()
				defer client.Close()
				host, e := connectHost()
				if e != nil {
					return
				}
				defer host.Close()
				deadline := time.Now().Add(24 * time.Hour)
				client.SetDeadline(deadline)
				host.SetDeadline(deadline)
				done := make(chan struct{})
				go func() {
					io.Copy(host, client)
					if sc, e := host.SyscallConn(); e == nil {
						sc.Control(func(fd uintptr) { syscall.Shutdown(int(fd), syscall.SHUT_WR) })
					}
					close(done)
				}()
				io.Copy(client, host)
				client.Close()
				host.Close()
				<-done
			}()
		default:
			client.Close()
		}
	}
}
