package core

import (
	"fmt"
	"syscall"
)

// CheckSpace prevents a single known-length copy from consuming the operator's
// entire filesystem. It is not a reservation against other concurrent writers.
func CheckSpace(dir string, bytes int64) error {
	var st syscall.Statfs_t
	if e := syscall.Statfs(dir, &st); e != nil {
		return e
	}
	const reserve = uint64(256) << 20
	free := st.Bavail * uint64(st.Bsize)
	if bytes < 0 || free < reserve || uint64(bytes) > free-reserve {
		return fmt.Errorf("insufficient free space at %s for %d bytes plus 256 MiB reserve", dir, bytes)
	}
	return nil
}
