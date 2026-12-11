package policy

import (
	"bytes"
	"context"
	"crypto/tls"
	"encoding/json"
	"errors"
	"io"
	"net"
	"net/http"
	"net/netip"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"syscall"
	"time"

	"bay.local/bay/internal/core"
)

// DNS names never opt into local service access. Dial the checked literal, not a second DNS answer.
var special = []netip.Prefix{netip.MustParsePrefix("0.0.0.0/8"), netip.MustParsePrefix("100.64.0.0/10"), netip.MustParsePrefix("192.0.0.0/24"), netip.MustParsePrefix("198.18.0.0/15"), netip.MustParsePrefix("240.0.0.0/4"), netip.MustParsePrefix("168.63.129.16/32"), netip.MustParsePrefix("64:ff9b::/96"), netip.MustParsePrefix("64:ff9b:1::/48"), netip.MustParsePrefix("2002::/16"), netip.MustParsePrefix("2001::/32")}

func publicIP(a netip.Addr, local []net.Addr) bool {
	a = a.Unmap()
	if !a.IsGlobalUnicast() || a.IsPrivate() {
		return false
	}
	for _, p := range special {
		if p.Contains(a) {
			return false
		}
	}
	for _, v := range local {
		p, e := netip.ParsePrefix(v.String())
		if e != nil {
			return false
		}
		if p.Contains(a) {
			return false
		}
	}
	return true
}
func serviceTransport() *http.Transport {
	return &http.Transport{DisableKeepAlives: true, DisableCompression: true, TLSClientConfig: &tls.Config{MinVersion: tls.VersionTLS12}, TLSHandshakeTimeout: 8 * time.Second, ResponseHeaderTimeout: 2 * time.Minute, MaxResponseHeaderBytes: 32768, DialContext: func(ctx context.Context, network, addr string) (net.Conn, error) {
		host, port, e := net.SplitHostPort(addr)
		if e != nil {
			return nil, e
		}
		d := net.Dialer{Timeout: 8 * time.Second}
		if a, e := netip.ParseAddr(host); e == nil && a.IsLoopback() {
			return d.DialContext(ctx, network, addr)
		}
		local, e := net.InterfaceAddrs()
		if e != nil {
			return nil, e
		}
		ips, e := net.DefaultResolver.LookupNetIP(ctx, "ip", host)
		if e != nil {
			return nil, e
		}
		for _, a := range ips {
			if !publicIP(a, local) {
				return nil, errors.New("non-public destination")
			}
		}
		for _, a := range ips {
			if c, e := d.DialContext(ctx, network, net.JoinHostPort(a.String(), port)); e == nil {
				return c, nil
			}
		}
		return nil, errors.New("destination unavailable")
	}}
}

type broker struct {
	directory string
	enabled   func() bool
	transport http.RoundTripper
}

const maxJSON = 4 << 20

// Tool schemas are data for guest-side functions; don't invite a provider's schema
// resolver to load another document from a URL or file.
func localSchema(v any) bool {
	switch s := v.(type) {
	case map[string]any:
		for key, value := range s {
			switch key {
			case "$ref", "$dynamicRef", "$recursiveRef", "$id":
				ref, ok := value.(string)
				if !ok || !strings.HasPrefix(ref, "#") {
					return false
				}
			}
			if !localSchema(value) {
				return false
			}
		}
	case []any:
		for _, item := range s {
			if !localSchema(item) {
				return false
			}
		}
	}
	return true
}

// Re-encode the checked JSON object. Duplicate keys cannot acquire another meaning in a provider parser.
// Only text completions and guest-executed function tools are admitted, not remote URL/media fetches or hosted tools.
func modelBody(r io.Reader, model string) (io.Reader, error) {
	fail := errors.New("unsupported model request")
	data, e := io.ReadAll(io.LimitReader(r, maxJSON+1))
	if e != nil || len(data) > maxJSON {
		return nil, fail
	}
	var m map[string]any
	dec := json.NewDecoder(bytes.NewReader(data))
	dec.UseNumber()
	if dec.Decode(&m) != nil || dec.Decode(new(any)) != io.EOF || m["model"] != model {
		return nil, fail
	}
	for k, v := range m {
		switch k {
		case "model", "messages":
		case "tools":
			tools, ok := v.([]any)
			if !ok {
				return nil, fail
			}
			for _, t := range tools {
				tool, ok := t.(map[string]any)
				if !ok || tool["type"] != "function" || len(tool) != 2 {
					return nil, fail
				}
				fn, ok := tool["function"].(map[string]any)
				if !ok || !localSchema(fn["parameters"]) {
					return nil, fail
				}
			}
		case "stream_options":
			o, ok := v.(map[string]any)
			if !ok || len(o) != 1 {
				return nil, fail
			}
			if _, ok = o["include_usage"].(bool); !ok {
				return nil, fail
			}
		case "chat_template_kwargs":
			// The pinned omp adapter sets preserve_thinking both here and at the top level.
			// Do not admit arbitrary template arguments or substitutions.
			prefs, ok := v.(map[string]any)
			if !ok || len(prefs) != 1 {
				return nil, fail
			}
			if _, ok = prefs["preserve_thinking"].(bool); !ok {
				return nil, fail
			}
		case "stream", "parallel_tool_calls", "store", "preserve_thinking":
			if _, ok := v.(bool); !ok {
				return nil, fail
			}
		case "max_tokens", "max_completion_tokens", "temperature", "top_p", "seed", "frequency_penalty", "presence_penalty", "n":
			if _, ok := v.(json.Number); !ok {
				return nil, fail
			}
		case "tool_choice", "reasoning_effort", "user":
			if _, ok := v.(string); !ok {
				return nil, fail
			}
		case "stop":
			switch q := v.(type) {
			case string:
			case []any:
				for _, s := range q {
					if _, ok := s.(string); !ok {
						return nil, fail
					}
				}
			default:
				return nil, fail
			}
		default:
			return nil, fail
		}
	}
	msgs, ok := m["messages"].([]any)
	if !ok || len(msgs) == 0 {
		return nil, fail
	}
	for _, v := range msgs {
		o, ok := v.(map[string]any)
		if !ok {
			return nil, fail
		}
		for k, v := range o {
			switch k {
			case "role", "name", "tool_call_id", "reasoning_content":
				if _, ok := v.(string); !ok {
					return nil, fail
				}
			case "tool_calls":
				cs, ok := v.([]any)
				if !ok {
					return nil, fail
				}
				for _, c := range cs {
					call, ok := c.(map[string]any)
					if !ok || call["type"] != "function" {
						return nil, fail
					}
				}
			case "content":
				switch c := v.(type) {
				case string, nil:
				case []any:
					for _, part := range c {
						p, ok := part.(map[string]any)
						if !ok || p["type"] != "text" || len(p) != 2 {
							return nil, fail
						}
						if _, ok = p["text"].(string); !ok {
							return nil, fail
						}
					}
				default:
					return nil, fail
				}
			default:
				return nil, fail
			}
		}
	}
	b, e := json.Marshal(m)
	return bytes.NewReader(b), e
}

func (b broker) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	deny := func() { http.Error(w, "route not granted", http.StatusForbidden) }
	if !b.enabled() || r.URL.IsAbs() || r.URL.Host != "" || r.URL.RawPath != "" || strings.ContainsAny(r.RequestURI, "%#\\") || r.Host != "127.0.0.1:48891" || r.Header.Get("Upgrade") != "" || len(r.TransferEncoding) > 1 {
		deny()
		return
	}
	s := strings.TrimPrefix(r.URL.Path, "/")
	name, p, ok := strings.Cut(s, "/")
	if !ok || !core.ValidID(name) {
		deny()
		return
	}
	p = "/" + p
	h, e := os.Open(filepath.Join(b.directory, name+".json"))
	if e != nil {
		deny()
		return
	}
	defer h.Close()
	if e = syscall.Flock(int(h.Fd()), syscall.LOCK_SH); e != nil {
		deny()
		return
	}
	live := func() bool { f, e := h.Stat(); return e == nil && f.Sys().(*syscall.Stat_t).Nlink == 1 && b.enabled() }
	g, e := readGrant(h)
	if e != nil || !live() || g.Name != name || !time.Now().Before(g.Expires) {
		deny()
		return
	}
	u, e := g.endpoint()
	if e != nil {
		deny()
		return
	}
	typ := ""
	coding := r.Header.Get("Content-Encoding")
	if coding != "" && !(g.Kind == "git" && g.Operation == "fetch" && r.Method == "POST" && coding == "gzip") {
		deny()
		return
	}
	switch g.Kind {
	case "model":
		if p != u.Path || r.URL.RawQuery != "" || r.URL.ForceQuery || r.Method != "POST" || strings.TrimSpace(strings.Split(r.Header.Get("Content-Type"), ";")[0]) != "application/json" {
			deny()
			return
		}
		typ = "application/json"
	case "git":
		service := "git-upload-pack"
		if g.Operation == "push" {
			service = "git-receive-pack"
		}
		switch {
		case r.Method == "GET" && p == u.Path+"/info/refs" && r.URL.RawQuery == "service="+service && r.ContentLength == 0:
		case r.Method == "POST" && p == u.Path+"/"+service && r.URL.RawQuery == "" && !r.URL.ForceQuery && r.Header.Get("Content-Type") == "application/x-"+service+"-request":
			typ = r.Header.Get("Content-Type")
		default:
			deny()
			return
		}
	}
	ctx, cancel := context.WithDeadline(r.Context(), g.Expires)
	// Interrupt a client stalled uploading a body or not reading the response.
	rc := http.NewResponseController(w)
	interrupted := make(chan struct{})
	detach := context.AfterFunc(ctx, func() {
		defer close(interrupted)
		_ = rc.SetReadDeadline(time.Now())
		_ = rc.SetWriteDeadline(time.Now())
	})
	done := make(chan struct{})
	monitorDone := make(chan struct{})
	go func() {
		defer close(monitorDone)
		tick := time.NewTicker(60 * time.Millisecond)
		defer tick.Stop()
		for {
			select {
			case <-done:
				return
			case <-ctx.Done():
				return
			case <-tick.C:
				if !live() {
					cancel()
					return
				}
			}
		}
	}()
	defer func() {
		close(done)
		<-monitorDone
		if !detach() {
			<-interrupted
		}
		cancel()
	}()
	var body io.Reader
	if r.Method == "POST" {
		if g.Kind == "model" {
			body, e = modelBody(r.Body, g.Model)
			if e != nil {
				deny()
				return
			}
		} else {
			if r.ContentLength > 512<<20 {
				http.Error(w, "request too large", http.StatusRequestEntityTooLarge)
				return
			}
			body = http.MaxBytesReader(w, r.Body, 512<<20)
		}
	}
	if !live() || ctx.Err() != nil {
		deny()
		return
	}
	dst := url.URL{Scheme: u.Scheme, Host: u.Host, Path: p, RawQuery: r.URL.RawQuery}
	req, e := http.NewRequestWithContext(ctx, r.Method, dst.String(), body)
	if e != nil {
		deny()
		return
	}
	if typ != "" {
		req.Header.Set("Content-Type", typ)
	}
	if g.Kind == "git" && r.Method == "POST" {
		req.ContentLength = r.ContentLength
		if coding != "" {
			req.Header.Set("Content-Encoding", coding)
		}
	}
	if g.Kind == "git" && r.Header.Get("Git-Protocol") == "version=2" {
		req.Header.Set("Git-Protocol", "version=2")
	}
	if g.Header != "" {
		req.Header.Set(g.Header, g.Secret)
	}
	res, e := b.transport.RoundTrip(req)
	if e != nil {
		http.Error(w, "service unavailable", 502)
		return
	}
	defer res.Body.Close()
	if res.StatusCode < 200 || res.StatusCode >= 300 {
		http.Error(w, "service rejected request", 502)
		return
	}
	if t := res.Header.Get("Content-Type"); t != "" {
		w.Header().Set("Content-Type", t)
	}
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(res.StatusCode)
	buf := make([]byte, 32768)
	for ctx.Err() == nil {
		n, err := res.Body.Read(buf)
		if n > 0 {
			if _, e = w.Write(buf[:n]); e != nil {
				return
			}
			if rc.Flush() != nil {
				return
			}
		}
		if err != nil {
			return
		}
	}
}
