package msb

import (
	"archive/tar"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path"
	"path/filepath"
	"strings"

	"bay.local/bay/internal/core"
)

func imageRef(digest string) string { return "bay.invalid/local:sha256-" + digest }
func safeMember(name string) bool {
	return name != "" && name != "." && path.Clean(name) == name && !path.IsAbs(name) && name != ".." && !strings.HasPrefix(name, "../") && !strings.ContainsAny(name, "\\\x00")
}
func checkImage(file string) error {
	f, e := os.Open(file)
	if e != nil {
		return e
	}
	defer f.Close()
	r := tar.NewReader(f)
	files := map[string]bool{}
	var manifest []struct {
		Config           string
		Layers, RepoTags []string
	}
	for {
		h, e := r.Next()
		if errors.Is(e, io.EOF) {
			break
		}
		if e != nil {
			return e
		}
		name := strings.TrimSuffix(strings.TrimPrefix(h.Name, "./"), "/")
		if !safeMember(name) || len(files) > 32768 {
			return fmt.Errorf("unsafe image member %q", h.Name)
		}
		if h.Typeflag == tar.TypeDir {
			continue
		}
		if h.Typeflag != tar.TypeReg || files[name] {
			return fmt.Errorf("duplicate or non-regular image member %q", name)
		}
		files[name] = true
		if name == "manifest.json" {
			if h.Size > 1<<20 {
				return errors.New("oversize image manifest")
			}
			p, e := io.ReadAll(r)
			if e != nil {
				return e
			}
			if e = json.Unmarshal(p, &manifest); e != nil {
				return e
			}
		}
	}
	if len(manifest) != 1 {
		return errors.New("require a single-image Docker save tar with manifest.json")
	}
	m := manifest[0]
	if !files[m.Config] || len(m.Layers) == 0 {
		return errors.New("image config/layers missing")
	}
	for _, l := range m.Layers {
		if !files[l] {
			return fmt.Errorf("image layer %q missing", l)
		}
	}
	for _, t := range m.RepoTags {
		if strings.Contains(strings.ToLower(t), "bay.invalid") {
			return errors.New("archive uses a reserved Bay tag")
		}
	}
	return nil
}
func (i installation) inspectImage(digest string) (string, error) {
	b, e := i.run("image", "inspect", "--format", "json", imageRef(digest))
	if e != nil {
		return "", e
	}
	var v struct{ Digest, Architecture, OS string }
	if e = json.Unmarshal(b, &v); e != nil {
		return "", e
	}
	if !strings.HasPrefix(v.Digest, "sha256:") || !core.ValidDigest(strings.TrimPrefix(v.Digest, "sha256:")) || v.OS != "linux" || v.Architecture != "amd64" {
		return "", fmt.Errorf("unsupported or invalid image identity: %s/%s %s", v.OS, v.Architecture, v.Digest)
	}
	return v.Digest, nil
}
func (i installation) cached(digest string) (string, error) {
	expected, e := os.ReadFile(filepath.Join(i.base, "images", digest))
	if e != nil {
		return "", fmt.Errorf("image not enrolled in runtime: %w", e)
	}
	actual, e := i.inspectImage(digest)
	if e != nil {
		return "", e
	}
	if string(expected) != actual {
		return "", errors.New("cached image manifest changed; reload the exact Bay image")
	}
	return actual, nil
}
func (d *Driver) LoadImage(digest string) error {
	if !core.ValidDigest(digest) {
		return errors.New("invalid image archive SHA-256")
	}
	i, e := d.setup()
	if e != nil {
		return e
	}
	return i.locked(func() error {
		file := filepath.Join(d.Root, "images", digest+".tar")
		s, e := os.Lstat(file)
		if e != nil {
			return e
		}
		if !s.Mode().IsRegular() || s.Size() <= 0 || s.Size() > 8<<30 {
			return errors.New("image archive must be a regular file of at most 8 GiB")
		}
		if e := pin(file, digest); e != nil {
			return e
		}
		if _, e := i.cached(digest); e == nil {
			return nil
		}
		if e := checkImage(file); e != nil {
			return e
		}
		if e = diskSpace(i.base, uint64(s.Size())+1<<30); e != nil {
			return e
		}
		if _, e = i.run("load", "--quiet", "--input", file, "--tag", imageRef(digest)); e != nil {
			return e
		}
		id, e := i.inspectImage(digest)
		if e != nil {
			return e
		}
		return core.AtomicWrite(filepath.Join(i.base, "images", digest), []byte(id), 0600)
	})
}
