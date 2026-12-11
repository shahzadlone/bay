package policy

import (
	"net"
	"net/http"
	"sync"
)

// The guest controls connections, including ones that never finish sending headers.
type limitedListener struct {
	net.Listener
	slots chan struct{}
	done  chan struct{}
	once  sync.Once
}

func (l *limitedListener) Accept() (net.Conn, error) {
	select {
	case l.slots <- struct{}{}:
	case <-l.done:
		return nil, net.ErrClosed
	}
	c, e := l.Listener.Accept()
	if e != nil {
		<-l.slots
		return nil, e
	}
	return &countedConn{Conn: c, release: func() { <-l.slots }}, nil
}
func (l *limitedListener) Close() error {
	l.once.Do(func() { close(l.done) })
	return l.Listener.Close()
}

type countedConn struct {
	net.Conn
	once    sync.Once
	release func()
}

func (c *countedConn) Close() error { e := c.Conn.Close(); c.once.Do(c.release); return e }

// Close() on http.Server does not wait for handlers. Fence admission and wait for any upstream streams too.
type drainingHandler struct {
	sync.RWMutex
	closed bool
	next   http.Handler
}

func (h *drainingHandler) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	h.RLock()
	defer h.RUnlock()
	if !h.closed {
		h.next.ServeHTTP(w, r)
	}
}
func (h *drainingHandler) drain() { h.Lock(); defer h.Unlock(); h.closed = true }
