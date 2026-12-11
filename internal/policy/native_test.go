package policy

import (
	"bufio"
	"context"
	"crypto/sha256"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

// Real v0.8.4, no registry pulls, real host credentials, external network destinations or existing MSB state.
// BAY_POLICY_MSB, BAY_POLICY_IMAGE and BAY_POLICY_GUEST select the verified local binary, archive and built guest helper.
func TestNativeEnforcement(t *testing.T) {
	msb := os.Getenv("BAY_POLICY_MSB")
	if msb == "" {
		t.Skip("requires explicit isolated KVM test inputs")
	}
	image, guest := os.Getenv("BAY_POLICY_IMAGE"), os.Getenv("BAY_POLICY_GUEST")
	for _, v := range []string{msb, image, guest} {
		if !filepath.IsAbs(v) {
			t.Fatal("all native inputs must be absolute paths")
		}
	}
	tmp, e := os.MkdirTemp("/tmp", "bnp-")
	if e != nil {
		t.Fatal(e)
	}
	defer os.RemoveAll(tmp)
	home := filepath.Join(tmp, "home")
	mh := filepath.Join(tmp, "m")
	for _, d := range []string{home, mh + "/bin", mh + "/lib"} {
		if e := os.MkdirAll(d, 0700); e != nil {
			t.Fatal(e)
		}
	}
	for dst, src := range map[string]string{mh + "/bin/msb": msb, mh + "/lib/libkrunfw.so.5": filepath.Join(filepath.Dir(msb), "libkrunfw.so.5.6.1"), mh + "/lib/libkrunfw.so": "libkrunfw.so.5"} {
		if e := os.Symlink(src, dst); e != nil {
			t.Fatal(e)
		}
	}
	run := func(args ...string) (string, error) {
		ctx, cancel := context.WithTimeout(context.Background(), 25*time.Second)
		defer cancel()
		cmd := exec.CommandContext(ctx, msb, args...)
		cmd.Env = []string{"MSB_HOME=" + mh, "HOME=" + home, "PATH=/usr/bin:/bin", "XDG_CONFIG_HOME=" + home + "/config", "XDG_DATA_HOME=" + home + "/data", "XDG_CACHE_HOME=" + home + "/cache", "XDG_STATE_HOME=" + home + "/state"}
		b, e := cmd.CombinedOutput()
		return strings.TrimSpace(string(b)), e
	}
	must := func(args ...string) string {
		t.Helper()
		s, e := run(args...)
		if e != nil {
			t.Fatalf("msb %s: %s (%v)", args[0], s, e)
		}
		return s
	}
	if s := must("--version"); !strings.Contains(s, "0.8.4") {
		t.Fatal("requires pinned msb v0.8.4")
	}
	must("image", "load", "-q", "-t", "isolation:test", "-i", image)
	root, p := project(t)
	dnsAddr := dnsWitness(t)
	const lookup = `gw=$(ip route | awk '/^default/{print $3}'); timeout 3 nslookup proof.example "$gw" 2>/dev/null | grep -q '192\.0\.2\.91' && printf resolved || printf denied`
	startVM := func(flags ...string) {
		t.Helper()
		a := []string{"create", "--local", "--name", p.VM, "-q", "-c", "1", "-m", "256M", "--pull", "never"}
		a = append(a, "--dns-nameserver", dnsAddr)
		a = append(a, flags...)
		a = append(a, "isolation:test")
		must(a...)
	}
	removeVM := func() { t.Helper(); must("stop", "--local", p.VM); must("rm", "--local", p.VM) }
	defer func() { run("stop", "--local", p.VM); run("rm", "--local", p.VM) }()
	sh := func(script string) string {
		t.Helper()
		return must("exec", "--no-tty", p.VM, "--", "sh", "-ec", script)
	}
	vmArgs := func(mode string) []string {
		t.Helper()
		p.Network = mode
		v, e := VMArgs(root, p)
		if e != nil {
			t.Fatal(e)
		}
		return v
	}
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method == "POST" && r.URL.Path == "/v1/chat/completions" && r.Header.Get("Authorization") == "Bearer TEST-CANARY" {
			io.WriteString(w, "verified relay")
			return
		}
		if r.Method == "GET" && r.URL.Path == "/canary" {
			io.WriteString(w, "host witness")
			return
		}
		http.Error(w, "mismatch", 403)
	}))
	defer server.Close()
	give(t, root, "Bearer TEST-CANARY\n", "grant-model", "--url", server.URL+"/v1/chat/completions", "--model", "test-model", "--ttl", "2m", "--header", "Authorization", "--credential-stdin", p.ID, "llm")
	_, port, e := net.SplitHostPort(strings.TrimPrefix(server.URL, "http://"))
	if e != nil {
		t.Fatal(e)
	}
	gateway := `a=$(ip route | awk '/^default/{print $3}'); wget -qO- -T 2 "http://$a:` + port + `/canary"`
	startVM("--net", "host")
	if sh(gateway) != "host witness" {
		t.Fatal("host positive control failed")
	}
	removeVM()
	// The CONNECT witness never makes a socket to the requested target. Both allowed and denied destinations use the same listener.
	witness := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method != "CONNECT" {
			http.Error(w, "expected CONNECT", 400)
			return
		}
		c, rw, e := w.(http.Hijacker).Hijack()
		if e != nil {
			return
		}
		defer c.Close()
		c.SetDeadline(time.Now().Add(3 * time.Second))
		fmt.Fprint(rw, "HTTP/1.1 200 OK\r\n\r\n")
		rw.Flush()
		req, e := http.ReadRequest(bufio.NewReader(rw))
		if e == nil && req.URL.Path == "/canary" {
			fmt.Fprint(rw, "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 6\r\n\r\npublic")
			rw.Flush()
		}
	}))
	defer witness.Close()
	startVM(append(vmArgs("open"), "--proxy", witness.URL)...)
	if sh(lookup) != "resolved" {
		t.Fatal("open gateway failed to resolve test name")
	}
	for _, a := range []string{"192.0.2.91", "10.25.1.1", "100.64.10.1", "169.254.169.254", "168.63.129.16", "240.1.2.3"} {
		want := "denied"
		if a == "192.0.2.91" {
			want = "public"
		}
		s := sh("wget -qO- -T 2 http://" + a + ":19001/canary 2>/dev/null || printf denied")
		if s != want {
			t.Errorf("open address %s: got %q want %q", a, s, want)
		}
	}
	if sh("("+gateway+") 2>/dev/null || printf denied") != "denied" {
		t.Error("open reached the host")
	}
	removeVM()
	checkDeny := func() {
		t.Helper()
		if sh(lookup) != "denied" {
			t.Errorf("%s resolved a data-plane DNS name", p.Network)
		}
		for _, address := range []string{"192.0.2.91", "10.25.1.1", "169.254.169.254"} {
			if got := sh("wget -qO- -T 2 http://" + address + ":19001/canary 2>/dev/null || printf denied"); got != "denied" {
				t.Errorf("%s permitted %s: %q", p.Network, address, got)
			}
		}
	}
	startVM(append(vmArgs("balanced"), "--proxy", witness.URL)...)
	checkDeny()
	f, e := os.Open(guest)
	if e != nil {
		t.Fatal(e)
	}
	h := sha256.New()
	_, e = io.Copy(h, f)
	f.Close()
	if e != nil {
		t.Fatal(e)
	}
	installRelay := func() {
		t.Helper()
		must("copy", "--local", guest, p.VM+":/tmp/bay-guest")
		if sh("sha256sum /tmp/bay-guest | cut -d' ' -f1") != fmt.Sprintf("%x", h.Sum(nil)) {
			t.Fatal("guest transfer changed helper bytes")
		}
		sh("chmod 0755 /tmp/bay-guest")
		must("exec", "-d", p.VM, "--", "/tmp/bay-guest", "relay")
		sh(fmt.Sprintf(`timeout 3 sh -ec 'until grep -Eq "0100007F:%04X +00000000:0000 +0A " /proc/net/tcp; do sleep 0.05; done'`, relayPort))
	}
	installRelay()
	post := `wget -qO- -T 2 --header 'Content-Type: application/json' --post-data '` + prompt + `' http://127.0.0.1:48891/llm/v1/chat/completions`
	if sh(post) != "verified relay" {
		t.Fatal("balanced grant did not reach service")
	}
	if sh("("+gateway+") 2>/dev/null || printf denied") != "denied" {
		t.Error("balanced reached ungranted host port")
	}
	testNativeGit(t, root, p.ID, sh)
	if e := Run(root, []string{"revoke", p.ID, "llm"}, io.Discard); e != nil {
		t.Fatal(e)
	}
	if sh("("+post+") 2>/dev/null || printf denied") != "denied" {
		t.Error("revoked grant forwarded")
	}
	removeVM()
	// Leave the host socket and an approved route live. A guest can start the relay itself, but the backend cannot connect it in off mode.
	give(t, root, "Bearer TEST-CANARY", "grant-model", "--url", server.URL+"/v1/chat/completions", "--model", "test-model", "--ttl", "2m", "--header", "Authorization", "--credential-stdin", p.ID, "llm")
	startVM(append(vmArgs("off"), "--proxy", witness.URL)...)
	checkDeny()
	installRelay()
	if sh("("+post+") 2>/dev/null || printf denied") != "denied" {
		t.Error("off exposed vsock broker")
	}
	if sh("("+gateway+") 2>/dev/null || printf denied") != "denied" {
		t.Error("off reached host")
	}
	removeVM()
}
