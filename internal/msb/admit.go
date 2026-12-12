package msb

import (
	"errors"
	"fmt"
	"math"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strconv"
	"strings"
	"syscall"

	"bay.local/bay/internal/core"
)

const mib = 1 << 20
const pressureCutoff = 1.0

// Admission describes the cold-boot resource decision for this process's host snapshot.
type Admission struct {
	Admitted    bool     `json:"admitted"`
	Reason      string   `json:"reason,omitempty"`
	CPUs        int      `json:"requested_cpus"`
	MemoryMiB   int      `json:"requested_memory_mib"`
	DiskGiB     int      `json:"requested_disk_gib"`
	MaxCPUs     int      `json:"max_cpus"`
	KVM         bool     `json:"kvm_accessible"`
	DiskBytes   *uint64  `json:"available_disk_bytes"`
	NeedDisk    uint64   `json:"required_disk_bytes"`
	HostBytes   *uint64  `json:"host_mem_available_bytes"`
	NeedHost    uint64   `json:"required_host_memory_bytes"`
	Cgroup      string   `json:"cgroup_state"`
	CgroupBytes *uint64  `json:"cgroup_headroom_bytes"`
	NeedCgroup  uint64   `json:"required_cgroup_headroom_bytes"`
	FullAvg10   *float64 `json:"host_memory_psi_full_avg10_percent"`
	Cutoff      float64  `json:"refuse_full_avg10_at_percent"`
}

func freeDisk(dir string) (uint64, error) {
	var s syscall.Statfs_t
	if err := syscall.Statfs(dir, &s); err != nil {
		return 0, err
	}
	return s.Bavail * uint64(s.Bsize), nil
}
func diskSpace(dir string, need uint64) error {
	n, e := freeDisk(dir)
	if e != nil {
		return e
	}
	return checkDisk(dir, n, need)
}
func checkDisk(dir string, n, need uint64) error {
	if n < need {
		return fmt.Errorf("insufficient free disk in %s: need %d MiB", dir, need/mib)
	}
	return nil
}

// A missing memory.max is normal at the hierarchy root or when the parent
// has not enabled the memory controller for its children.
func cgroupFree(proc, root string) (*uint64, error) {
	b, e := os.ReadFile(filepath.Join(proc, "self/cgroup"))
	if e != nil {
		return nil, e
	}
	for _, line := range strings.Split(string(b), "\n") {
		rel, ok := strings.CutPrefix(line, "0::")
		if !ok {
			continue
		}
		if !filepath.IsAbs(rel) || filepath.Clean(rel) != rel {
			return nil, errors.New("invalid unified cgroup path")
		}
		var free *uint64
		for p := filepath.Join(root, rel); ; p = filepath.Dir(p) {
			data, e := os.ReadFile(filepath.Join(p, "memory.max"))
			switch {
			case errors.Is(e, os.ErrNotExist):
				// Verify that this is an accessible cgroup, not a missing mount or stale membership.
				if _, e = os.Stat(filepath.Join(p, "cgroup.controllers")); e != nil {
					return nil, e
				}
				if p != root {
					enabled, e := os.ReadFile(filepath.Join(filepath.Dir(p), "cgroup.subtree_control"))
					if e != nil {
						return nil, e
					}
					if slices.Contains(strings.Fields(string(enabled)), "memory") {
						return nil, fmt.Errorf("missing memory.max in %s", p)
					}
				}
			case e != nil:
				return nil, e
			case strings.TrimSpace(string(data)) != "max":
				limit, e := strconv.ParseUint(strings.TrimSpace(string(data)), 10, 64)
				if e != nil {
					return nil, e
				}
				b, e := os.ReadFile(filepath.Join(p, "memory.current"))
				if e != nil {
					return nil, e
				}
				used, e := strconv.ParseUint(strings.TrimSpace(string(b)), 10, 64)
				if e != nil {
					return nil, e
				}
				headroom := limit - min(limit, used)
				if free == nil || headroom < *free {
					free = &headroom
				}
			}
			if p == root {
				break
			}
		}
		return free, nil
	}
	return nil, errors.New("unified cgroup membership unavailable")
}

func hostAvailable(proc string) (uint64, error) {
	b, e := os.ReadFile(filepath.Join(proc, "meminfo"))
	if e != nil {
		return 0, e
	}
	for _, line := range strings.Split(string(b), "\n") {
		if s, ok := strings.CutPrefix(line, "MemAvailable:"); ok {
			f := strings.Fields(s)
			if len(f) == 2 && f[1] == "kB" {
				n, e := strconv.ParseUint(f[0], 10, 64)
				if e == nil && n <= math.MaxUint64/1024 {
					return n * 1024, nil
				}
			}
			break
		}
	}
	return 0, errors.New("missing or malformed host MemAvailable")
}
func hostPressure(proc string) (float64, error) {
	b, e := os.ReadFile(filepath.Join(proc, "pressure/memory"))
	if e != nil {
		return 0, e
	}
	for _, line := range strings.Split(string(b), "\n") {
		f := strings.Fields(line)
		if len(f) < 2 || f[0] != "full" {
			continue
		}
		for _, field := range f[1:] {
			if s, ok := strings.CutPrefix(field, "avg10="); ok {
				n, e := strconv.ParseFloat(s, 64)
				if e == nil && n >= 0 && n <= 100 {
					return n, nil
				}
				break
			}
		}
	}
	return 0, errors.New("missing or malformed host memory pressure full avg10")
}

// ColdBootAdmission probes resources only. dir must be on the runtime filesystem.
func ColdBootAdmission(dir string, mem, cpus, diskGiB int) Admission {
	return measureAdmission(dir, mem, cpus, diskGiB, "/proc", "/sys/fs/cgroup", "/dev/kvm", freeDisk)
}
func measureAdmission(dir string, mem, cpus, diskGiB int, proc, cgroups, kvm string, disk func(string) (uint64, error)) Admission {
	r := Admission{CPUs: cpus, MemoryMiB: mem, DiskGiB: diskGiB, MaxCPUs: min(16, runtime.NumCPU()), Cgroup: "indeterminate", Cutoff: pressureCutoff}
	refuse := func(e error) {
		if r.Reason == "" {
			r.Reason = e.Error()
		}
	}
	if !core.ValidDiskGiB(diskGiB) {
		refuse(fmt.Errorf("unsupported root disk capacity: %d GiB", diskGiB))
		return r
	}
	if cpus < 1 || cpus > r.MaxCPUs || mem < 128 || mem > 16384 {
		refuse(fmt.Errorf("invalid VM allocation: %d MiB, %d CPUs", mem, cpus))
	}
	r.NeedDisk = uint64(diskGiB)<<30 + 256*mib
	r.NeedHost = uint64(mem+1024) * mib
	r.NeedCgroup = uint64(mem+128) * mib
	f, e := os.OpenFile(kvm, os.O_RDWR, 0)
	if e != nil {
		refuse(fmt.Errorf("KVM unavailable: %w", e))
	} else {
		f.Close()
		r.KVM = true
	}
	if n, e := disk(dir); e != nil {
		refuse(fmt.Errorf("available disk in %s unavailable: %w", dir, e))
	} else {
		r.DiskBytes = &n
		if e = checkDisk(dir, n, r.NeedDisk); e != nil {
			refuse(e)
		}
	}
	if n, e := hostAvailable(proc); e != nil {
		refuse(e)
	} else {
		r.HostBytes = &n
		if n < r.NeedHost {
			refuse(errors.New("insufficient host RAM (reserve 1 GiB after boot)"))
		}
	}
	if n, e := cgroupFree(proc, cgroups); e != nil {
		refuse(fmt.Errorf("cgroup memory headroom unavailable: %w", e))
	} else if n == nil {
		r.Cgroup = "unlimited"
	} else {
		r.Cgroup = "finite"
		r.CgroupBytes = n
		if *n < r.NeedCgroup {
			refuse(errors.New("insufficient cgroup memory headroom"))
		}
	}
	if n, e := hostPressure(proc); e != nil {
		refuse(e)
	} else {
		r.FullAvg10 = &n
		if n >= r.Cutoff {
			refuse(fmt.Errorf("memory pressure too high (%.2f%% full stall)", n))
		}
	}
	r.Admitted = r.Reason == ""
	return r
}
func admit(dir string, mem, cpus, diskGiB int) error {
	r := ColdBootAdmission(dir, mem, cpus, diskGiB)
	if !r.Admitted {
		return errors.New(r.Reason)
	}
	return nil
}
