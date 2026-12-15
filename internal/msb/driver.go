package msb

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"path/filepath"
	"slices"
	"strconv"
	"time"

	"bay.local/bay/internal/core"
	"bay.local/bay/internal/policy"
)

func validVM(vm string) error {
	if !core.ValidID(vm) {
		return fmt.Errorf("invalid VM identifier %q", vm)
	}
	return nil
}
func (i installation) list() (map[string]string, error) {
	b, e := i.run("--local", "list", "--format", "json")
	if e != nil {
		return nil, e
	}
	var rows []struct{ Name, Status string }
	if e = json.Unmarshal(b, &rows); e != nil {
		return nil, e
	}
	if rows == nil {
		return nil, errors.New("invalid null runtime census")
	}
	m := make(map[string]string, len(rows))
	for _, r := range rows {
		if r.Name == "" || m[r.Name] != "" {
			return nil, errors.New("invalid or duplicate runtime record")
		}
		switch r.Status {
		case "Stopped":
			m[r.Name] = "stopped"
		case "Running":
			m[r.Name] = "running"
		default:
			m[r.Name] = "unknown:" + r.Status
		}
	}
	return m, nil
}
func (d *Driver) List() (map[string]string, error) {
	i, e := d.setup()
	if e != nil {
		return nil, e
	}
	return i.list()
}
func (i installation) state(vm string) (string, error) {
	m, e := i.list()
	if e != nil {
		return "", e
	}
	switch m[vm] {
	case "":
		return "missing", nil
	case "running", "stopped":
		return m[vm], nil
	default:
		return "", fmt.Errorf("sandbox %s requires reconciliation: %s", vm, m[vm])
	}
}
func (d *Driver) State(vm string) (string, error) {
	if e := validVM(vm); e != nil {
		return "", e
	}
	i, e := d.setup()
	if e != nil {
		return "", e
	}
	return i.state(vm)
}
func (d *Driver) Create(p *core.Project, extra []string) error { return d.launch(p, extra, "") }
func (d *Driver) Restore(p *core.Project, path string, extra []string) error {
	if !filepath.IsAbs(path) {
		return errors.New("restore requires absolute archive path")
	}
	return d.launch(p, extra, path)
}
func (d *Driver) launch(p *core.Project, extra []string, snapshot string) error {
	if p == nil || !core.ValidDigest(p.Image) {
		return errors.New("invalid project image digest")
	}
	diskGiB := p.DiskSizeGiB()
	if !core.ValidDiskGiB(diskGiB) {
		return fmt.Errorf("unsupported root disk capacity: %d GiB", diskGiB)
	}
	if e := validVM(p.VM); e != nil {
		return e
	}
	expected, e := policy.VMArgs(d.Root, p)
	if e != nil {
		return e
	}
	if len(extra) == 0 || !slices.Equal(expected, extra) {
		return errors.New("runtime arguments do not match the project's network policy")
	}
	i, e := d.setup()
	if e != nil {
		return e
	}
	return i.locked(func() error {
		state, e := i.state(p.VM)
		if e != nil {
			return e
		}
		if state != "missing" {
			return fmt.Errorf("sandbox %s already exists (%s); reconcile first", p.VM, state)
		}
		id, e := i.cached(p.Image)
		if e != nil {
			return e
		}
		if e = admit(i.base, p.Memory, p.CPUs, diskGiB); e != nil {
			return e
		}
		a := []string{"--local", "create", "--quiet", "--name", p.VM, "--cpus", strconv.Itoa(p.CPUs), "--memory", strconv.Itoa(p.Memory) + "M", "--pull", "never"}
		// Native inspect omits size_mib on restored disks. Preserve the
		// verified capacity for subsequent cold-start admission, without
		// supplying a grow-filesystem option to restore.
		a = append(a, "--label", "bay.disk-gib="+strconv.Itoa(diskGiB))
		a = append(a, extra...)
		if snapshot != "" {
			if e = validateArchive(snapshot, imageRef(p.Image), id, diskGiB, i.base); e != nil {
				return fmt.Errorf("refusing snapshot: %w", e)
			}
			a = append(a, "--from-snapshot", snapshot)
		} else {
			a = append(a, "--root-disk", strconv.Itoa(diskGiB)+"G", imageRef(p.Image))
		}
		if _, e = i.run(a...); e != nil {
			return fmt.Errorf("creating %s; check actual runtime state before retry: %w", p.VM, e)
		}
		if snapshot != "" {
			return i.stop(p.VM)
		}
		_, e = i.run("--local", "ping", p.VM)
		return e
	})
}
func (d *Driver) Start(vm string) error {
	if e := validVM(vm); e != nil {
		return e
	}
	i, e := d.setup()
	if e != nil {
		return e
	}
	return i.locked(func() error {
		b, e := i.run("--local", "inspect", "--format", "json", vm)
		if e != nil {
			return e
		}
		var v struct {
			Status string
			Config struct {
				Labels map[string]string
				Image  struct {
					Oci struct {
						Root struct {
							Kind    string
							SizeMiB *int `json:"size_mib"`
						} `json:"root_disk"`
					}
				}
				Resources struct {
					CPUs   int
					Memory int `json:"memory_mib"`
				}
			}
		}
		if e = json.Unmarshal(b, &v); e != nil {
			return e
		}
		if v.Status != "Stopped" {
			return fmt.Errorf("cannot start %s in state %s", vm, v.Status)
		}
		r := v.Config.Resources
		root := v.Config.Image.Oci.Root
		diskGiB, e := inspectedCapacity(root.Kind, root.SizeMiB, v.Config.Labels)
		if e != nil {
			return e
		}
		if e = admit(i.base, r.Memory, r.CPUs, diskGiB); e != nil {
			return e
		}
		if _, e = i.run("--local", "start", "--quiet", vm); e != nil {
			return e
		}
		_, e = i.run("--local", "ping", vm)
		return e
	})
}
func inspectedCapacity(kind string, sizeMiB *int, labels map[string]string) (int, error) {
	if kind != "managed" {
		return 0, errors.New("expected a managed OCI root disk")
	}
	// Before configurable capacity, Bay only created and restored 2 GiB disks.
	n := 2
	if label, ok := labels["bay.disk-gib"]; ok {
		v, e := strconv.Atoi(label)
		if e != nil || !core.ValidDiskGiB(v) {
			return 0, fmt.Errorf("invalid enrolled disk capacity %q", label)
		}
		n = v
	}
	if sizeMiB != nil && *sizeMiB != n*1024 {
		return 0, fmt.Errorf("native root disk is %d MiB, expected %d GiB", *sizeMiB, n)
	}
	return n, nil
}
func (i installation) stop(vm string) error {
	_, e := i.run("--local", "stop", "--quiet", "--timeout", "30", vm)
	return e
}
func (d *Driver) Stop(vm string) error {
	if e := validVM(vm); e != nil {
		return e
	}
	i, e := d.setup()
	if e != nil {
		return e
	}
	return i.stop(vm)
}
func (d *Driver) Remove(vm string) error {
	if e := validVM(vm); e != nil {
		return e
	}
	i, e := d.setup()
	if e != nil {
		return e
	}
	_, e = i.run("--local", "remove", "--quiet", vm)
	return e
}
func (d *Driver) Detach(vm string, argv []string) error {
	if e := validVM(vm); e != nil {
		return e
	}
	if len(argv) == 0 {
		return errors.New("missing guest argv")
	}
	i, e := d.setup()
	if e != nil {
		return e
	}
	_, e = i.run(append([]string{"--local", "exec", "--detach", vm, "--"}, argv...)...)
	return e
}
func (d *Driver) Exec(vm string, argv []string, stdin io.Reader, stdout, stderr io.Writer, tty bool) error {
	return d.exec(context.Background(), vm, argv, stdin, stdout, stderr, tty)
}

// Probe runs a non-interactive query without exposing guest diagnostics to
// the terminal. Reject truncated replies instead of parsing a partial result.
func (d *Driver) Probe(ctx context.Context, vm string, argv []string) ([]byte, error) {
	const limit = 8 << 20
	out := bounded{max: limit + 1}
	if err := d.exec(ctx, vm, argv, nil, &out, nil, false); err != nil {
		return nil, err
	}
	if out.buf.Len() > limit {
		return nil, errors.New("guest query exceeded 8 MiB")
	}
	return out.buf.Bytes(), nil
}

func (d *Driver) exec(ctx context.Context, vm string, argv []string, stdin io.Reader, stdout, stderr io.Writer, tty bool) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	if e := validVM(vm); e != nil {
		return e
	}
	if len(argv) == 0 {
		return errors.New("missing guest argv")
	}
	i, e := d.setup()
	if e != nil {
		return e
	}
	mode := "--stream"
	if tty {
		mode = "--tty"
	}
	a := append([]string{"--local", "exec", mode, vm, "--"}, argv...)
	cmd := i.command(ctx, a...)
	cmd.Stdin = stdin
	cmd.Stdout = stdout
	cmd.Stderr = stderr
	if stderr == nil {
		cmd.Stderr = io.Discard
	}
	cmd.WaitDelay = 3 * time.Second
	return cmd.Run()
}

// ShortAlias identifies the private /tmp directory for an operator retiring an entire Bay home.
func (d *Driver) ShortAlias() (string, error) {
	i, e := d.setup()
	if e != nil {
		return "", e
	}
	return filepath.Dir(i.short), nil
}
