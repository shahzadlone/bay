package profile

import (
	"bufio"
	"bytes"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"sort"
	"strings"
)

func registry(root string) (*os.File, error) {
	r, err := absDir(root)
	if err != nil {
		return nil, err
	}
	defer r.Close()
	return lockedDir(r, "profiles")
}

func blob(d *os.File, area, id string) ([]byte, *bundle, error) {
	if !digestRE.MatchString(id) {
		return nil, nil, errors.New("expected lowercase SHA-256 profile digest")
	}
	data, err := readFile(d, area+"/"+id, maxBundle)
	if err != nil {
		return nil, nil, err
	}
	b, err := parseBundle(data, id)
	return data, b, err
}

func storeBlob(d *os.File, area, id string, data []byte) error {
	p, err := dirAt(d, area, true)
	if err != nil {
		return err
	}
	defer p.Close()
	return immutable(p, id, data)
}

// Resolve verifies a pin or follows an operator-approved local @channel.
func Resolve(root, ref string) (string, error) {
	d, err := registry(root)
	if err != nil {
		return "", err
	}
	defer d.Close()
	if ch, ok := strings.CutPrefix(ref, "@"); ok {
		channel, err := loadChannel(d, ch)
		if err != nil {
			return "", err
		}
		if channel.id == "" {
			return "", errors.New("unpublished profile channel")
		}
		return channel.id, nil
	}
	_, _, err = blob(d, "bundles", ref)
	if err != nil {
		return "", err
	}
	return ref, nil
}

// OpenBundle returns exactly the bytes checked; it does not reopen by name.
func OpenBundle(root, id string) (io.ReadCloser, error) {
	d, err := registry(root)
	if err != nil {
		return nil, err
	}
	defer d.Close()
	data, _, err := blob(d, "bundles", id)
	if err != nil {
		return nil, err
	}
	return io.NopCloser(bytes.NewReader(data)), nil
}

// Install restores a verified immutable artifact, never advancing a channel.
func Install(root, id string, src io.Reader) error {
	if !digestRE.MatchString(id) {
		return errors.New("invalid profile digest")
	}
	data, err := bounded(src, maxBundle)
	if err != nil {
		return err
	}
	if _, err := parseBundle(data, id); err != nil {
		return err
	}
	d, err := registry(root)
	if err != nil {
		return err
	}
	defer d.Close()
	return storeBlob(d, "bundles", id, data)
}

func expanded(old, next *bundle) bool {
	prior := byTarget(old)
	for _, e := range next.Files {
		if prior[e.To].mapping != e.mapping {
			return true
		}
	}
	return false
}

func printEntry(w io.Writer, prefix string, e entry) {
	fmt.Fprintf(w, "%s %s <- %s (%s)\n", prefix, e.To, e.From, e.Mode)
	for text := e.Text; text != ""; {
		line, rest, nl := strings.Cut(text, "\n")
		fmt.Fprintf(w, "%s | %s\n", prefix, line)
		if !nl {
			fmt.Fprintln(w, "  \\ no final newline")
		}
		text = rest
	}
}

func review(w io.Writer, ch, base, id string, old, next *bundle) error {
	bw := bufio.NewWriter(w)
	fmt.Fprintf(bw, "channel @%s (previous %s)\nReview every changed byte. Text, including skills and editor configuration, can execute in the guest.\n", ch, base)
	if expanded(old, next) {
		fmt.Fprintln(bw, "Scope changes: publication requires --approve-scope.")
	}
	prior, after := byTarget(old), byTarget(next)
	keys := make([]string, 0, len(prior)+len(after))
	for k := range prior {
		keys = append(keys, k)
	}
	for k := range after {
		if _, ok := prior[k]; !ok {
			keys = append(keys, k)
		}
	}
	sort.Strings(keys)
	for _, k := range keys {
		a, aok := prior[k]
		b, bok := after[k]
		if aok && bok && a == b {
			continue
		}
		if aok {
			printEntry(bw, "-", a)
		}
		if bok {
			printEntry(bw, "+", b)
		}
	}
	fmt.Fprintln(bw, "digest", id)
	return bw.Flush()
}

// Capture exactly one explicitly named external file, keeping the channel's
// other target mappings. No absolute host path enters the resulting artifact.
func importFile(file, target, mode string, old *bundle) ([]byte, *bundle, error) {
	if !explicitPath(file) {
		return nil, nil, errors.New("invalid import path")
	}
	leaf := filepath.Base(file)
	m := mapping{leaf, target, mode}
	if err := validMapping(m); err != nil {
		return nil, nil, err
	}
	d, err := absDir(filepath.Dir(file))
	if err != nil {
		return nil, nil, err
	}
	defer d.Close()
	raw, err := readFile(d, leaf, maxText)
	if err != nil {
		return nil, nil, err
	}
	b := &bundle{Version: 1, Files: []entry{{m, string(raw)}}}
	if old != nil {
		for _, e := range old.Files {
			if e.To != target {
				b.Files = append(b.Files, e)
			}
		}
	}
	sort.Slice(b.Files, func(i, j int) bool { return b.Files[i].To < b.Files[j].To })
	if err := b.validate(); err != nil {
		return nil, nil, err
	}
	data, err := json.Marshal(b)
	if err == nil && len(data) > maxBundle {
		err = errors.New("encoded profile exceeds size limit")
	}
	return data, b, err
}

// Run implements local and signed profile publication and distribution. Reviews bind
// candidate AND prior channel head; stale reviews cannot clobber intervening work.
func Run(root string, args []string, out io.Writer) error {
	if len(args) == 0 {
		return errors.New("profile: expected diff, diff-file, publish, resolve, keygen, trust, sign, export-release, inspect-release or import-release")
	}
	verb := args[0]
	switch verb {
	case "keygen", "trust", "export-release", "inspect-release", "import-release":
		return signedCommand(root, verb, args[1:], out)
	}
	if verb == "resolve" {
		if len(args) != 2 {
			return errors.New("usage: profile resolve DIGEST|@channel")
		}
		id, err := Resolve(root, args[1])
		if err == nil {
			_, err = fmt.Fprintln(out, id)
		}
		return err
	}
	fs := flag.NewFlagSet("profile "+verb, flag.ContinueOnError)
	fs.SetOutput(io.Discard)
	var scope bool
	var target, mode, keyFile string
	ch := fs.String("channel", "", "local channel")
	switch verb {
	case "diff-file":
		fs.StringVar(&target, "to", "", "guest target")
		fs.StringVar(&mode, "mode", "", "managed or seed")
	case "sign":
		fs.StringVar(&keyFile, "key-file", "", "external Ed25519 PKCS#8 PEM identity")
		fallthrough
	case "publish":
		fs.BoolVar(&scope, "approve-scope", false, "approve changed source, target and mode mappings")
	case "diff":
	default:
		return errors.New("unknown profile command")
	}
	if err := fs.Parse(args[1:]); err != nil || !channelRE.MatchString(*ch) || fs.NArg() != 1 {
		return errors.New("expected --channel NAME, options, then one manifest, file, or digest")
	}
	d, err := registry(root)
	if err != nil {
		return err
	}
	defer d.Close()
	channel, err := loadChannel(d, *ch)
	if err != nil {
		return err
	}
	base, old := channel.id, channel.bundle
	reviews, err := dirAt(d, "reviews", true)
	if err != nil {
		return err
	}
	defer reviews.Close()
	arg := fs.Arg(0)
	if verb == "publish" || verb == "sign" {
		if verb == "publish" && channel.Key != "" {
			return errors.New("cannot publish unsigned to a signed channel; use profile sign or import-release")
		}
		if verb == "sign" && (channel.Key == "" || keyFile == "") {
			return errors.New("sign needs a frozen channel trust pin and an explicit --key-file outside BAY_HOME")
		}
		if !digestRE.MatchString(arg) {
			return errors.New("publish requires the SHA-256 digest from review")
		}
		receipt, err := readFile(reviews, *ch, 256)
		if err != nil {
			return fmt.Errorf("review required: %w", err)
		}
		if string(receipt) != channel.reviewBase()+"\n"+arg {
			return errors.New("stale or missing matching review; diff this channel again")
		}
		data, next, err := blob(d, "candidates", arg)
		if err != nil {
			return err
		}
		if expanded(old, next) && !scope {
			return errors.New("new or changed mappings require explicit --approve-scope")
		}
		if verb == "sign" {
			a, err := signCandidate(root, keyFile, arg, channel)
			if err != nil {
				return err
			}
			channel.Head = a
		}
		if err := storeBlob(d, "bundles", arg, data); err != nil {
			return err
		}
		if err = saveChannel(d, channel, arg); err == nil {
			_, err = fmt.Fprintln(out, arg)
		}
		return err
	}
	var data []byte
	var next *bundle
	switch {
	case verb == "diff-file":
		data, next, err = importFile(arg, target, mode, old)
	case digestRE.MatchString(arg):
		data, next, err = blob(d, "bundles", arg)
	default:
		data, next, err = capture(arg)
	}
	if err != nil {
		return err
	}
	id := digest(data)
	if err := review(out, *ch, base, id, old, next); err != nil {
		return err
	}
	if err := storeBlob(d, "candidates", id, data); err != nil {
		return err
	}
	return replaceFile(reviews, *ch, []byte(channel.reviewBase()+"\n"+id), 0600)
}
