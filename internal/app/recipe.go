package app

import (
	"bay.local/bay/internal/core"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"os"
)

// A recipe contains guest settings, never host hooks, secrets or a folder binding.
type Recipe struct {
	Version int      `json:"version"`
	Image   string   `json:"image"`
	Repo    string   `json:"repo"`
	Commit  string   `json:"commit"`
	Profile string   `json:"profile"`
	Network string   `json:"network"`
	Entry   string   `json:"entry"`
	Args    []string `json:"args"`
	Cwd     string   `json:"cwd"`
	CPUs    int      `json:"cpus"`
	Memory  int      `json:"memory_mib"`
	DiskGiB int      `json:"disk_gib,omitempty"`
}

func applyRecipe(fs *flag.FlagSet, file string, p *core.Project, source, preset *string, args *[]string, commit *string) error {
	f, e := os.Open(file)
	if e != nil {
		return e
	}
	defer f.Close()
	st, e := f.Stat()
	if e != nil {
		return e
	}
	if !st.Mode().IsRegular() || st.Size() > 65536 {
		return errors.New("recipe must be a regular JSON file <=64 KiB")
	}
	var r Recipe
	d := json.NewDecoder(f)
	d.DisallowUnknownFields()
	if e = d.Decode(&r); e != nil {
		return e
	}
	if d.Decode(new(any)) != io.EOF {
		return errors.New("trailing recipe data")
	}
	if r.Version != 1 {
		return fmt.Errorf("unsupported recipe version %d", r.Version)
	}
	explicit := map[string]bool{}
	fs.Visit(func(f *flag.Flag) { explicit[f.Name] = true })
	set := func(key string, dest *string, value string) {
		if !explicit[key] && value != "" {
			*dest = value
		}
	}
	set("image", &p.Image, r.Image)
	set("repo", source, r.Repo)
	set("commit", commit, r.Commit)
	set("profile", &p.Profile, r.Profile)
	set("network", &p.Network, r.Network)
	set("entry", preset, r.Entry)
	set("cwd", &p.Cwd, r.Cwd)
	if !explicit["memory"] && r.Memory != 0 {
		p.Memory = r.Memory
	}
	if !explicit["cpus"] && r.CPUs != 0 {
		p.CPUs = r.CPUs
	}
	if !explicit["disk-gib"] && r.DiskGiB != 0 {
		p.DiskGiB = r.DiskGiB
	}
	if *args == nil && !explicit["entry"] {
		*args = r.Args
	}
	return nil
}
