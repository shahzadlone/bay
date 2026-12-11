package policy

import (
	"context"
	"crypto/x509"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"bay.local/bay/internal/core"
)

func TestMain(m *testing.M) {
	if len(os.Args) > 1 && os.Args[1] == "policy" {
		if err := Run(os.Getenv("BAY_HOME"), os.Args[2:], os.Stdout); err != nil {
			fmt.Fprintln(os.Stderr, err)
			os.Exit(1)
		}
		os.Exit(0)
	}
	os.Exit(m.Run())
}
func project(t *testing.T) (string, *core.Project) {
	t.Helper()
	root := filepath.Join(t.TempDir(), "private")
	s, e := core.Open(root)
	if e != nil {
		t.Fatal(e)
	}
	vm, e := core.NewVM()
	if e != nil {
		t.Fatal(e)
	}
	p := &core.Project{Version: 1, ID: "demo", VM: vm, Image: strings.Repeat("a", 64), Network: "balanced", CPUs: 1, Memory: 256, Owner: s.Owner(), Generation: 1, Phase: "running"}
	if e = s.Save(p); e != nil {
		t.Fatal(e)
	}
	if e = Start(root, p); e != nil {
		t.Fatal(e)
	}
	t.Cleanup(func() {
		if e := Stop(root, p); e != nil {
			t.Error(e)
		}
	})
	return root, p
}
func give(t *testing.T, root string, secret string, args ...string) {
	t.Helper()
	cmd := exec.Command(os.Args[0], append([]string{"policy"}, args...)...)
	cmd.Env = []string{"BAY_HOME=" + root}
	cmd.Stdin = strings.NewReader(secret)
	if o, e := cmd.CombinedOutput(); e != nil {
		t.Fatalf("grant: %s (%v)", o, e)
	}
}
func client(root string, p *core.Project) *http.Client {
	return &http.Client{Transport: &http.Transport{DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
		return (&net.Dialer{}).DialContext(ctx, "unix", socketPath(socketDir(root, p.VM)))
	}}, Timeout: 5 * time.Second}
}

const prompt = `{"model":"test-model","messages":[{"role":"user","content":"hello"}]}`

func request(t *testing.T, c *http.Client, m, path, typ, body string) *http.Response {
	t.Helper()
	r, e := http.NewRequest(m, "http://127.0.0.1:48891"+path, strings.NewReader(body))
	if e != nil {
		t.Fatal(e)
	}
	r.Header.Set("Content-Type", typ)
	r.Header.Set("Authorization", "TEST guest must not override")
	r.Header.Set("X-Forwarded-Host", "other.invalid")
	res, e := c.Do(r)
	if e != nil {
		t.Fatal(e)
	}
	return res
}
func check(t *testing.T, r *http.Response, status int) string {
	t.Helper()
	defer r.Body.Close()
	data, e := io.ReadAll(r.Body)
	if e != nil || r.StatusCode != status {
		t.Fatalf("expected %d: got %d %s, %v", status, r.StatusCode, data, e)
	}
	return string(data)
}
func TestScopedModel(t *testing.T) {
	root, p := project(t)
	var calls atomic.Int32
	up := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		calls.Add(1)
		if r.Header.Get("Authorization") != "Bearer TEST-NOT-A-REAL-KEY" || r.Header.Get("X-Forwarded-Host") != "" || r.URL.RequestURI() != "/v1/chat/completions" {
			t.Error("incorrect upstream request")
		}
		io.WriteString(w, "completion ok")
	}))
	defer up.Close()
	give(t, root, "Bearer TEST-NOT-A-REAL-KEY\n", "grant-model", "--model", "test-model", "--url", up.URL+"/v1/chat/completions", "--ttl", "1h", "--header", "Authorization", "--credential-stdin", p.ID, "llm")
	c := client(root, p)
	path := "/llm/v1/chat/completions"
	if s := check(t, request(t, c, "POST", path, "application/json", prompt), 200); s != "completion ok" {
		t.Fatal(s)
	}
	for _, v := range [][3]string{{"GET", path, prompt}, {"POST", path + "?other=1", prompt}, {"POST", "/llm/other/chat/completions", prompt}, {"POST", "/other/v1/chat/completions", prompt}, {"POST", "/llm/v1/%63hat/completions", prompt}, {"POST", path, strings.Replace(prompt, "test-model", "other", 1)}, {"POST", path, strings.Replace(prompt, `"hello"`, `[{"type":"image_url","image_url":{"url":"https://other.invalid/"}}]`, 1)}} {
		check(t, request(t, c, v[0], v[1], "application/json", v[2]), 403)
	}
	if calls.Load() != 1 {
		t.Fatal("unapproved request reached service")
	}
	var list strings.Builder
	if e := Run(root, []string{"list", p.ID}, &list); e != nil || strings.Contains(list.String(), "TEST-NOT-A-REAL-KEY") {
		t.Fatal("grant list failed or disclosed header value")
	}
}
func TestGitRepositoryAndRedirect(t *testing.T) {
	root, p := project(t)
	var escaped atomic.Bool
	other := httptest.NewServer(http.HandlerFunc(func(http.ResponseWriter, *http.Request) { escaped.Store(true) }))
	defer other.Close()
	var count atomic.Int32
	up := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		count.Add(1)
		if r.Method == "POST" {
			http.Redirect(w, r, other.URL, 307)
			return
		}
		io.WriteString(w, "refs")
	}))
	defer up.Close()
	give(t, root, "", "grant-git", "--url", up.URL+"/org/repo.git", "--operation", "fetch", "--ttl", "5m", p.ID, "origin")
	c := client(root, p)
	if s := check(t, request(t, c, "GET", "/origin/org/repo.git/info/refs?service=git-upload-pack", "", ""), 200); s != "refs" {
		t.Fatal(s)
	}
	for _, s := range []string{"org/other.git/info/refs?service=git-upload-pack", "org/repo.git/info/refs?service=git-receive-pack", "org/repo.git/info/refs?service=git-upload-pack&repo=other", "org/repo.git/../other.git/info/refs?service=git-upload-pack"} {
		check(t, request(t, c, "GET", "/origin/"+s, "", ""), 403)
	}
	check(t, request(t, c, "POST", "/origin/org/repo.git/git-upload-pack", "application/x-git-upload-pack-request", "0000"), 502)
	if escaped.Load() || count.Load() != 2 {
		t.Fatal("request crossed grant boundary")
	}
}
func TestStreamFences(t *testing.T) {
	for _, fence := range []string{"revoke", "expire", "stop"} {
		t.Run(fence, func(t *testing.T) {
			root, p := project(t)
			closed := make(chan struct{})
			release := make(chan struct{})
			up := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
				defer close(closed)
				io.Copy(io.Discard, r.Body)
				fmt.Fprintln(w, "streaming")
				w.(http.Flusher).Flush()
				select {
				case <-r.Context().Done():
				case <-release:
				}
			}))
			defer up.Close()
			defer close(release)
			ttl := "1h"
			if fence == "expire" {
				ttl = "1s"
			}
			// Start the TTL in this process: instrumented child teardown alone
			// can consume a one-second grant before the first request is sent.
			if err := Run(root, []string{"grant-model", "--model", "test-model", "--url", up.URL + "/v1/chat/completions", "--ttl", ttl, p.ID, "llm"}, io.Discard); err != nil {
				t.Fatal(err)
			}
			c := client(root, p)
			res := request(t, c, "POST", "/llm/v1/chat/completions", "application/json", prompt)
			defer res.Body.Close()
			if res.StatusCode != http.StatusOK {
				t.Fatalf("upstream stream not admitted: status %d", res.StatusCode)
			}
			buf := make([]byte, 10)
			if _, e := io.ReadFull(res.Body, buf); e != nil {
				t.Fatal(e)
			}
			if string(buf) != "streaming\n" {
				t.Fatalf("not the live upstream stream: %q", buf)
			}
			switch fence {
			case "revoke":
				if e := Run(root, []string{"revoke", p.ID, "llm"}, io.Discard); e != nil {
					t.Fatal(e)
				}
			case "stop":
				if e := Stop(root, p); e != nil {
					t.Fatal(e)
				}
			}
			select {
			case <-closed:
			case <-time.After(4 * time.Second):
				t.Fatal("upstream still active")
			}
			if fence != "stop" {
				check(t, request(t, c, "POST", "/llm/v1/chat/completions", "application/json", prompt), 403)
			}
		})
	}
}
func TestGrantEndpoint(t *testing.T) {
	for _, s := range []string{"http://example.org/v1/chat/completions", "http://localhost:8192/v1/chat/completions", "https://a:b@example.org/v1/chat/completions", "https://example.org/v1/../v1/chat/completions", "https://example.org/%76/chat/completions", "https://example.org/v1/chat/completions#", "http://127.0.0.1:80/v1/chat/completions"} {
		g := grant{Kind: "model", Model: "test-model", URL: s}
		if _, e := g.endpoint(); e == nil {
			t.Error("accepted invalid endpoint", s)
		}
	}
}
func TestOnlyCheckedModelReachesProvider(t *testing.T) {
	r, e := modelBody(strings.NewReader(`{"model":"other","model":"allowed","messages":[{"role":"user","content":"hello"}]}`), "allowed")
	if e != nil {
		t.Fatal(e)
	}
	b, e := io.ReadAll(r)
	if e != nil || strings.Contains(string(b), "other") || !json.Valid(b) {
		t.Fatal("ambiguous model left in forwarded bytes")
	}
}

func TestModelThinkingAndSchema(t *testing.T) {
	for _, tc := range []struct {
		options string
		allow   bool
	}{
		{`"preserve_thinking":true,"chat_template_kwargs":{"preserve_thinking":true}`, true},
		{`"chat_template_kwargs":{"template_file":"unapproved"}`, false},
		{`"tools":[{"type":"function","function":{"name":"lookup","parameters":{"$ref":"file:///unapproved"}}}]`, false},
	} {
		body := strings.TrimSuffix(prompt, "}") + "," + tc.options + "}"
		_, err := modelBody(strings.NewReader(body), "test-model")
		if (err == nil) != tc.allow {
			t.Errorf("unexpected decision for %s", tc.options)
		}
	}
}

func TestServiceVerifiesTLSBeforeSendingCredential(t *testing.T) {
	var received atomic.Int32
	up := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("Authorization") != "Bearer TEST-TLS" {
			t.Error("incorrect credential")
		}
		received.Add(1)
		w.WriteHeader(204)
	}))
	defer up.Close()
	for _, tc := range []struct {
		trust bool
		name  string
		allow bool
	}{
		{false, "", false}, {true, "wrong.invalid", false}, {true, "", true},
	} {
		tr := serviceTransport()
		tr.TLSClientConfig.RootCAs = x509.NewCertPool()
		if tc.trust {
			tr.TLSClientConfig.RootCAs.AddCert(up.Certificate())
		}
		tr.TLSClientConfig.ServerName = tc.name
		r, e := http.NewRequest("POST", up.URL+"/v1/chat/completions", strings.NewReader(prompt))
		if e != nil {
			t.Fatal(e)
		}
		r.Header.Set("Authorization", "Bearer TEST-TLS")
		res, e := tr.RoundTrip(r)
		if res != nil {
			res.Body.Close()
		}
		if (e == nil) != tc.allow {
			t.Fatalf("unexpected TLS outcome for %+v: %v", tc, e)
		}
	}
	if received.Load() != 1 {
		t.Fatal("credential-bearing request crossed TLS trust boundary")
	}
}
