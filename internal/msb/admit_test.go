package msb

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestCapacityResourceSnapshot(t *testing.T) {
	root := t.TempDir()
	put := func(path, data string) {
		t.Helper()
		p := filepath.Join(root, path)
		if e := os.MkdirAll(filepath.Dir(p), 0700); e != nil {
			t.Fatal(e)
		}
		if e := os.WriteFile(p, []byte(data), 0600); e != nil {
			t.Fatal(e)
		}
	}
	put("proc/meminfo", "MemAvailable: 4194304 kB\n")
	put("proc/pressure/memory", "full avg10=0.99 avg60=0.00\n")
	put("proc/self/cgroup", "0::/scope/child\n")
	put("cg/cgroup.controllers", "memory\n")
	put("cg/scope/memory.max", "max\n")
	put("cg/scope/child/memory.max", "max\n")
	put("kvm", "")
	disk := uint64(2<<30 + 256*mib)
	snapshot := func() Admission {
		return measureAdmission(root, 384, 1, 2, filepath.Join(root, "proc"), filepath.Join(root, "cg"), filepath.Join(root, "kvm"), func(string) (uint64, error) { return disk, nil })
	}
	if r := snapshot(); !r.Admitted || r.Cgroup != "unlimited" || r.CgroupBytes != nil || *r.HostBytes != 4<<30 {
		t.Fatalf("unexpected healthy snapshot: %+v", r)
	}
	put("proc/pressure/memory", "full avg10=1.00\n")
	if r := snapshot(); r.Admitted || !strings.Contains(r.Reason, "pressure") || *r.FullAvg10 != r.Cutoff || *r.DiskBytes != r.NeedDisk || r.NeedHost != 1408*mib || r.NeedCgroup != 512*mib {
		t.Fatalf("pressure boundary: %+v", r)
	}
	put("proc/pressure/memory", "full avg10=0.50\n")
	disk--
	if r := snapshot(); r.Admitted || !strings.Contains(r.Reason, "disk") || *r.DiskBytes != r.NeedDisk-1 || *r.FullAvg10 != 0.5 {
		t.Fatalf("disk boundary: %+v", r)
	}
	disk++
	put("cg/scope/child/memory.max", "4294967296")
	put("cg/scope/child/memory.current", "0")
	put("cg/scope/memory.max", "536870912")
	put("cg/scope/memory.current", "1")
	if r := snapshot(); r.Admitted || r.Cgroup != "finite" || *r.CgroupBytes != 512*mib-1 || !strings.Contains(r.Reason, "cgroup") {
		t.Fatalf("ancestor boundary: %+v", r)
	}
	put("cg/scope/memory.current", "bad")
	if r := snapshot(); r.Admitted || r.Cgroup != "indeterminate" || r.CgroupBytes != nil {
		t.Fatalf("unknown headroom: %+v", r)
	}
	put("cg/scope/memory.max", "max")
	put("proc/pressure/memory", "full avg10=NaN\n")
	if r := snapshot(); r.Admitted || r.FullAvg10 != nil {
		t.Fatalf("invalid pressure: %+v", r)
	}
	put("proc/pressure/memory", "full avg10=0\n")
	put("proc/meminfo", "MemAvailable: 4194304 bytes\n")
	if r := snapshot(); r.Admitted || r.HostBytes != nil {
		t.Fatalf("invalid memory: %+v", r)
	}
}
