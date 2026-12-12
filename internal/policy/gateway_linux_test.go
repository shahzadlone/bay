package policy

import (
	"context"
	"net"
	"net/http"
	"net/http/httputil"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// Run only from tests/e2e/model_gateway.py, which creates the network namespace,
// verifies release artifacts and starts the trusted-side services.
func TestPiScopedGateway(t *testing.T) {
	pi := os.Getenv("BAY_TEST_GATEWAY_PI")
	if pi == "" {
		t.Skip("requires isolated model_gateway.py harness")
	}
	interfaces, err := net.Interfaces()
	if err != nil || len(interfaces) != 1 || interfaces[0].Flags&net.FlagLoopback == 0 {
		t.Fatal("expected loopback-only network namespace")
	}
	root, p := project(t)
	c := client(root, p)
	// Stand in only for the vsock relay. Keep the real per-project Unix broker,
	// exact HTTP Host, production grant storage and revocation.
	l, err := net.Listen("tcp4", "127.0.0.1:48891")
	if err != nil {
		t.Fatal(err)
	}
	srv := &http.Server{Handler: &httputil.ReverseProxy{Director: func(r *http.Request) {
		r.URL.Scheme, r.URL.Host = "http", r.Host
	}, Transport: c.Transport}}
	go srv.Serve(l)
	defer srv.Close()
	const model = "lm-studio/bay-witness"
	for _, name := range []string{"selected", "missing"} {
		give(t, root, "Bearer synthetic-client-"+name+"\n", "grant-model", "--model", model, "--url", "http://127.0.0.1:4000/v1/chat/completions", "--ttl", "2m", "--header", "Authorization", "--credential-stdin", p.ID, name)
	}
	home := t.TempDir()
	agent := filepath.Join(home, ".pi", "agent")
	if err := os.MkdirAll(agent, 0700); err != nil {
		t.Fatal(err)
	}
	config := `{"providers":{"bay":{"api":"openai-completions","baseUrl":"http://127.0.0.1:48891/selected/v1","models":[{"id":"` + model + `"}]}}}`
	if err := os.WriteFile(filepath.Join(agent, "models.json"), []byte(config), 0600); err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithTimeout(context.Background(), 20*time.Second)
	defer cancel()
	cmd := exec.CommandContext(ctx, pi, "--offline", "--no-session", "--provider", "bay", "--model", model, "--api-key", "guest-placeholder", "-p", "Reply to the witness")
	cmd.Dir, cmd.Env = home, []string{"HOME=" + home, "PATH=/usr/bin:/bin", "PI_CODING_AGENT_DIR=" + agent}
	out, err := cmd.CombinedOutput()
	if err != nil || !strings.Contains(string(out), "BAY_SCOPED_REPLY") {
		t.Fatalf("missing Pi reply: %v: %s", err, out)
	}
	const path = "/selected/v1/chat/completions"
	body := strings.Replace(prompt, "test-model", model, 1)
	for _, route := range []string{"/selected/v1/models", "/selected/v1/usage", "/selected/v1/snapshot"} {
		check(t, request(t, c, "GET", route, "", ""), 403)
	}
	for _, route := range []string{"/selected/v1/credential", "/selected/v1/responses", "/absent/v1/chat/completions"} {
		check(t, request(t, c, "POST", route, "application/json", body), 403)
	}
	for _, other := range []string{"lm-studio/other", "bay-witness", "@smol", model + ",lm-studio/other"} {
		check(t, request(t, c, "POST", path, "application/json", strings.Replace(body, model, other, 1)), 403)
	}
	check(t, request(t, c, "POST", "/missing/v1/chat/completions", "application/json", body), 502)
	give(t, root, "", "revoke", p.ID, "selected")
	check(t, request(t, c, "POST", path, "application/json", body), 403)
}
