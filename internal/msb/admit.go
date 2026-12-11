package msb

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strconv"
	"strings"
	"syscall"

	"bay.local/bay/internal/core"
)

const mib = 1 << 20

func diskSpace(dir string, need uint64) error {
	var s syscall.Statfs_t
	if e := syscall.Statfs(dir, &s); e != nil {
		return e
	}
	if s.Bavail*uint64(s.Bsize) < need {
		return fmt.Errorf("insufficient free disk in %s: need %d MiB", dir, need/mib)
	}
	return nil
}
func cgroupFree() (uint64, error) {
	b, e := os.ReadFile("/proc/self/cgroup")
	if e != nil {
		return 0, e
	}
	var free uint64 = ^uint64(0)
	const root = "/sys/fs/cgroup"
	for _, line := range strings.Split(string(b), "\n") {
		rel, ok := strings.CutPrefix(line, "0::/")
		if !ok {
			continue
		}
		p := filepath.Join(root, filepath.Clean("/"+rel))
		for {
			max, e := os.ReadFile(filepath.Join(p, "memory.max"))
			if e != nil && !os.IsNotExist(e) {
				return 0, e
			}
			if e == nil && strings.TrimSpace(string(max)) != "max" {
				limit, e := strconv.ParseUint(strings.TrimSpace(string(max)), 10, 64)
				if e != nil {
					return 0, e
				}
				cur, e := os.ReadFile(filepath.Join(p, "memory.current"))
				if e != nil {
					return 0, e
				}
				used, e := strconv.ParseUint(strings.TrimSpace(string(cur)), 10, 64)
				if e != nil {
					return 0, e
				}
				if used >= limit {
					return 0, nil
				}
				free = min(free, limit-used)
			}
			if p == root {
				break
			}
			p = filepath.Dir(p)
		}
	}
	return free, nil
}
func admit(dir string, mem, cpus, diskGiB int) error {
	if !core.ValidDiskGiB(diskGiB) {
		return fmt.Errorf("unsupported root disk capacity: %d GiB", diskGiB)
	}
	if cpus < 1 || cpus > min(16, runtime.NumCPU()) || mem < 128 || mem > 16384 {
		return fmt.Errorf("invalid VM allocation: %d MiB, %d CPUs", mem, cpus)
	}
	f, e := os.OpenFile("/dev/kvm", os.O_RDWR, 0)
	if e != nil {
		return fmt.Errorf("KVM unavailable: %w", e)
	}
	f.Close()
	if e = diskSpace(dir, uint64(diskGiB)<<30+256*mib); e != nil {
		return e
	}
	data, e := os.ReadFile("/proc/meminfo")
	if e != nil {
		return e
	}
	var avail uint64
	for _, line := range strings.Split(string(data), "\n") {
		if strings.HasPrefix(line, "MemAvailable:") {
			_, e = fmt.Sscanf(line, "MemAvailable: %d kB", &avail)
			if e != nil {
				return e
			}
			break
		}
	}
	if avail*1024 < uint64(mem+1024)*mib {
		return errors.New("insufficient host RAM (reserve 1 GiB after boot)")
	}
	cg, e := cgroupFree()
	if e != nil {
		return e
	}
	if cg < uint64(mem+128)*mib {
		return errors.New("insufficient cgroup memory headroom")
	}
	pressure, e := os.ReadFile("/proc/pressure/memory")
	if e != nil {
		return e
	}
	for _, line := range strings.Split(string(pressure), "\n") {
		if strings.HasPrefix(line, "full ") {
			var stall float64
			if _, e = fmt.Sscanf(line, "full avg10=%f", &stall); e != nil {
				return e
			}
			if stall >= 1 {
				return fmt.Errorf("memory pressure too high (%.2f%% full stall)", stall)
			}
			return nil
		}
	}
	return errors.New("host memory pressure unavailable")
}
