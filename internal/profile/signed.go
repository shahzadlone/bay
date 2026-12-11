package profile

import (
	"bytes"
	"crypto/ed25519"
	"crypto/rand"
	"crypto/x509"
	"encoding/hex"
	"encoding/json"
	"encoding/pem"
	"errors"
	"flag"
	"fmt"
	"io"
	"math"
	"os"
	"path/filepath"
	"strings"
	"syscall"
)

// The Ed25519 message is the canonical JSON of claim. Its fixed type separates
// Bay releases from signatures in other applications/protocols.
const releaseType = "bay.profile.release.v1"

type claim struct {
	Type      string `json:"type"`
	Channel   string `json:"channel"`
	PublicKey string `json:"public_key"`
	Sequence  uint64 `json:"sequence"`
	Digest    string `json:"digest"`
}

type attestation struct {
	Claim     claim  `json:"claim"`
	Signature string `json:"signature"`
}

type release struct {
	Approval attestation     `json:"approval"`
	Bundle   json.RawMessage `json:"bundle"`
}

// Signature trust and the last accepted sequence advance as one atomic local
// record. Losing that record loses trust: a release cannot enroll its own key.
// Existing unsigned channels remain plain digests; never convert either mode
// implicitly. Artifact installation (including project restore) never writes here.
type channel struct {
	Version int          `json:"version"`
	Name    string       `json:"channel"`
	Key     string       `json:"public_key"`
	Floor   uint64       `json:"minimum_sequence"`
	Head    *attestation `json:"head"`
	id      string
	bundle  *bundle
	raw     []byte // exact bytes verified while reading the head
}

func canonical(data []byte, obj any) error {
	if err := json.Unmarshal(data, obj); err != nil {
		return errors.New("invalid signed profile JSON")
	}
	b, err := json.Marshal(obj)
	if err != nil || !bytes.Equal(b, data) {
		return errors.New("noncanonical signed profile JSON")
	}
	return nil
}

func (c *channel) verify(a *attestation) error {
	q := a.Claim
	if c.Key == "" || q.Type != releaseType || q.Channel != c.Name || q.PublicKey != c.Key || q.Sequence == 0 || q.Sequence < c.Floor || !digestRE.MatchString(q.Digest) {
		return errors.New("release does not match the trusted channel, key, sequence floor or digest")
	}
	pub, err := hex.DecodeString(c.Key)
	if err != nil || len(pub) != ed25519.PublicKeySize {
		return errors.New("invalid pinned public key")
	}
	sig, err := hex.DecodeString(a.Signature)
	if err != nil || len(sig) != ed25519.SignatureSize || hex.EncodeToString(sig) != a.Signature {
		return errors.New("invalid release signature encoding")
	}
	message, err := json.Marshal(q)
	if err != nil {
		return err
	}
	if !ed25519.Verify(ed25519.PublicKey(pub), message, sig) {
		return errors.New("invalid Ed25519 release signature")
	}
	return nil
}

func loadChannel(d *os.File, name string) (*channel, error) {
	if !channelRE.MatchString(name) {
		return nil, errors.New("invalid profile channel")
	}
	c := &channel{Name: name}
	raw, err := readFile(d, "channels/"+name, 2048)
	if errors.Is(err, os.ErrNotExist) {
		return c, nil
	}
	if err != nil {
		return nil, err
	}
	if digestRE.Match(raw) {
		c.id = string(raw)
	} else {
		if err := canonical(raw, c); err != nil {
			return nil, err
		}
		if c.Name != name || c.Version != 1 || c.Floor == 0 || !digestRE.MatchString(c.Key) {
			return nil, errors.New("invalid signed channel trust record")
		}
		if c.Head == nil {
			return c, nil
		}
		if err := c.verify(c.Head); err != nil {
			return nil, err
		}
		c.id = c.Head.Claim.Digest
	}
	c.raw, c.bundle, err = blob(d, "bundles", c.id)
	if err != nil {
		return nil, err
	}
	return c, nil
}

func (c *channel) last() uint64 {
	if c.Head == nil {
		return 0
	}
	return c.Head.Claim.Sequence
}
func (c *channel) reviewBase() string {
	if c.Key == "" {
		return c.id
	}
	return fmt.Sprintf("signed:%s:%d:%d:%s", c.Key, c.Floor, c.last(), c.id)
}
func saveChannel(d *os.File, c *channel, id string) error {
	data := []byte(id)
	if c.Key != "" {
		var err error
		data, err = json.Marshal(c)
		if err != nil {
			return err
		}
	}
	ch, err := dirAt(d, "channels", true)
	if err != nil {
		return err
	}
	defer ch.Close()
	return replaceFile(ch, c.Name, data, 0600)
}

// All identity file access is explicit, no symlink parents, no implicit lookup
// in the operator home. Never generate/load identities inside the Bay registry.
func outsideRegistry(root, name string) (*os.File, string, error) {
	if name == "" {
		return nil, "", errors.New("missing external file path")
	}
	for _, part := range strings.Split(name, "/") {
		if part == ".." {
			return nil, "", errors.New("external path may not contain ..")
		}
	}
	abs, err := filepath.Abs(name)
	if err != nil {
		return nil, "", err
	}
	r, err := filepath.Abs(root)
	if err != nil {
		return nil, "", err
	}
	rel, err := filepath.Rel(r, abs)
	if err != nil || (rel != ".." && !strings.HasPrefix(rel, "../")) {
		return nil, "", errors.New("file must be outside BAY_HOME")
	}
	p, err := absDir(filepath.Dir(abs))
	if err != nil {
		return nil, "", err
	}
	return p, filepath.Base(abs), nil
}

func identityDir(root, name string) (*os.File, string, error) {
	d, leaf, err := outsideRegistry(root, name)
	if err != nil {
		return nil, "", err
	}
	fi, err := d.Stat()
	if err != nil || fi.Mode().Perm()&0077 != 0 || fi.Sys().(*syscall.Stat_t).Uid != uint32(os.Geteuid()) {
		d.Close()
		return nil, "", errors.New("use an operator-owned 0700 directory outside BAY_HOME for the signing key")
	}
	return d, leaf, nil
}

func exclusiveFile(d *os.File, leaf string, data []byte) error {
	f, err := os.OpenFile(at(d, leaf), os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0600)
	if err != nil {
		return err
	}
	_, err = f.Write(data)
	if err == nil {
		err = f.Sync()
	}
	if e := f.Close(); err == nil {
		err = e
	}
	if err != nil {
		os.Remove(at(d, leaf))
		return err
	}
	return d.Sync()
}

func generateIdentity(root, name string, out io.Writer) error {
	d, leaf, err := identityDir(root, name)
	if err != nil {
		return err
	}
	defer d.Close()
	pub, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		return err
	}
	defer clear(priv)
	der, err := x509.MarshalPKCS8PrivateKey(priv)
	if err != nil {
		return err
	}
	defer clear(der)
	data := pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: der})
	defer clear(data)
	if err := exclusiveFile(d, leaf, data); err != nil {
		return err
	}
	_, err = fmt.Fprintln(out, hex.EncodeToString(pub))
	return err
}

func signCandidate(root, keyFile, id string, c *channel) (*attestation, error) {
	if c.Key == "" {
		return nil, errors.New("use profile trust before signing for this channel")
	}
	if c.last() == math.MaxUint64 {
		return nil, errors.New("channel sequence exhausted")
	}
	d, leaf, err := identityDir(root, keyFile)
	if err != nil {
		return nil, err
	}
	defer d.Close()
	raw, err := readRestricted(d, leaf, 4096, true)
	if err != nil {
		return nil, err
	}
	defer clear(raw)
	block, rest := pem.Decode(raw)
	if block == nil || block.Type != "PRIVATE KEY" || len(bytes.TrimSpace(rest)) != 0 || len(block.Headers) != 0 {
		return nil, errors.New("expected one Ed25519 PKCS#8 PRIVATE KEY")
	}
	defer clear(block.Bytes)
	key, err := x509.ParsePKCS8PrivateKey(block.Bytes)
	priv, ok := key.(ed25519.PrivateKey)
	if err != nil || !ok {
		return nil, errors.New("expected Ed25519 PKCS#8 key")
	}
	defer clear(priv)
	if hex.EncodeToString(priv.Public().(ed25519.PublicKey)) != c.Key {
		return nil, errors.New("private key does not match frozen channel pin")
	}
	seq := c.last() + 1
	if seq < c.Floor {
		seq = c.Floor
	}
	q := claim{releaseType, c.Name, c.Key, seq, id}
	message, err := json.Marshal(q)
	if err != nil {
		return nil, err
	}
	return &attestation{q, hex.EncodeToString(ed25519.Sign(priv, message))}, nil
}

func signedCommand(root, verb string, args []string, out io.Writer) error {
	fs := flag.NewFlagSet("profile "+verb, flag.ContinueOnError)
	fs.SetOutput(io.Discard)
	var name, output, key, expect string
	var floor uint64
	var scope bool
	if verb != "keygen" {
		fs.StringVar(&name, "channel", "", "signed channel name")
	}
	switch verb {
	case "keygen", "export-release":
		fs.StringVar(&output, "out", "", "new external output file")
	case "trust":
		fs.StringVar(&key, "public-key", "", "out-of-band Ed25519 raw public key in hex")
		fs.Uint64Var(&floor, "min-seq", 0, "first acceptable sequence")
	case "import-release":
		fs.StringVar(&expect, "expect", "", "expected profile digest")
		fs.BoolVar(&scope, "approve-scope", false, "approve changed scope")
	}
	if err := fs.Parse(args); err != nil {
		return err
	}
	if verb == "keygen" {
		if output == "" || fs.NArg() != 0 {
			return errors.New("usage: profile keygen --out FILE")
		}
		return generateIdentity(root, output, out)
	}
	if !channelRE.MatchString(name) {
		return errors.New("an explicit --channel NAME is required")
	}
	d, err := registry(root)
	if err != nil {
		return err
	}
	defer d.Close()
	c, err := loadChannel(d, name)
	if err != nil {
		return err
	}
	switch verb {
	case "trust":
		if fs.NArg() != 0 || !digestRE.MatchString(key) || floor == 0 {
			return errors.New("usage: profile trust --channel NAME --public-key HEX --min-seq N (positive)")
		}
		if c.Key != "" {
			if c.Key == key && c.Floor == floor {
				return nil
			}
			return errors.New("signed channel trust pin and minimum sequence are frozen; choose a new channel")
		}
		if c.id != "" {
			return errors.New("channel already has an unsigned head; choose a new name")
		}
		c.Version = 1
		c.Key = key
		c.Floor = floor
		return saveChannel(d, c, "")
	case "export-release":
		if fs.NArg() != 0 || output == "" {
			return errors.New("usage: profile export-release --channel NAME --out FILE")
		}
		if c.Head == nil {
			return errors.New("no signed release for channel")
		}
		raw, err := json.Marshal(release{*c.Head, c.raw})
		if err != nil {
			return err
		}
		dest, leaf, err := outsideRegistry(root, output)
		if err != nil {
			return err
		}
		defer dest.Close()
		if err := checkDirectory(dest); err != nil {
			return err
		}
		return exclusiveFile(dest, leaf, raw)
	case "inspect-release", "import-release":
		if c.Key == "" {
			return errors.New("trust the owner's public key and minimum sequence out of band first")
		}
		if fs.NArg() != 1 {
			return errors.New("expected one external signed release file")
		}
		if verb == "import-release" && !digestRE.MatchString(expect) {
			return errors.New("--expect must be the reviewed profile digest")
		}
		src, leaf, err := outsideRegistry(root, fs.Arg(0))
		if err != nil {
			return err
		}
		defer src.Close()
		raw, err := readFile(src, leaf, maxBundle+2048)
		if err != nil {
			return err
		}
		var r release
		if err := canonical(raw, &r); err != nil {
			return err
		}
		if err := c.verify(&r.Approval); err != nil {
			return err
		}
		q := r.Approval.Claim
		if q.Sequence <= c.last() {
			return errors.New("stale or replayed signed release sequence")
		}
		next, err := parseBundle(r.Bundle, q.Digest)
		if err != nil {
			return err
		}
		if verb == "inspect-release" {
			if _, err := fmt.Fprintf(out, "verified Ed25519 %s sequence %d\n", c.Key, q.Sequence); err != nil {
				return err
			}
			return review(out, name, c.id, q.Digest, c.bundle, next)
		}
		if expect != q.Digest {
			return errors.New("signed release does not match --expect digest")
		}
		if expanded(c.bundle, next) && !scope {
			return errors.New("new or changed signed mappings require --approve-scope")
		}
		if err := storeBlob(d, "bundles", q.Digest, r.Bundle); err != nil {
			return err
		}
		c.Head = &r.Approval
		if err := saveChannel(d, c, q.Digest); err != nil {
			return err
		}
		_, err = fmt.Fprintln(out, q.Digest)
		return err
	}
	return errors.New("unknown signature command")
}
