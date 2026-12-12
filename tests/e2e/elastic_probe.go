//go:build linux

// Build with CGO_ENABLED=0 go build -o elastic-probe tests/e2e/elastic_probe.go.
package main

import (
	"bufio"
	"crypto/rand"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"syscall"
)

type sample struct {
	Stage     string      `json:"stage"`
	Total     uint64      `json:"disk_total_bytes"`
	Free      uint64      `json:"disk_free_bytes"`
	Available uint64      `json:"disk_available_bytes"`
	File      *fileSample `json:"open_file,omitempty"`
}

type fileSample struct {
	Size      int64  `json:"size_bytes"`
	Allocated int64  `json:"allocated_bytes"`
	Links     uint64 `json:"links"`
}

func probe(dir string, memoryBytes int, fileBytes int64, input io.Reader, output io.Writer) (err error) {
	parent, err := os.Open(dir)
	if err != nil {
		return err
	}
	defer parent.Close()
	enc, ack := json.NewEncoder(output), bufio.NewReader(input)
	var f *os.File
	stage := func(name string) error {
		var s syscall.Statfs_t
		if err := syscall.Fstatfs(int(parent.Fd()), &s); err != nil {
			return err
		}
		unit := uint64(s.Frsize)
		if unit == 0 {
			unit = uint64(s.Bsize)
		}
		e := sample{Stage: name, Total: s.Blocks * unit, Free: s.Bfree * unit, Available: s.Bavail * unit}
		if f != nil {
			var st syscall.Stat_t
			if err := syscall.Fstat(int(f.Fd()), &st); err != nil {
				return err
			}
			e.File = &fileSample{st.Size, st.Blocks * 512, uint64(st.Nlink)}
		}
		if err := enc.Encode(e); err != nil {
			return err
		}
		b, err := ack.ReadByte()
		if err != nil {
			return fmt.Errorf("%s acknowledgement: %w", name, err)
		}
		if b != '\n' {
			return fmt.Errorf("%s: expected newline acknowledgement", name)
		}
		return nil
	}
	if err := stage("before"); err != nil {
		return err
	}
	mem, err := syscall.Mmap(-1, 0, memoryBytes, syscall.PROT_READ|syscall.PROT_WRITE, syscall.MAP_PRIVATE|syscall.MAP_ANON)
	if err != nil {
		return err
	}
	page := os.Getpagesize()
	for i := 0; i < len(mem); i += page {
		mem[i] = 1
	}
	heldErr := stage("memory-held")
	if err := syscall.Munmap(mem); err != nil {
		return err
	}
	if heldErr != nil {
		return heldErr
	}
	if err := stage("memory-released"); err != nil {
		return err
	}
	f, err = os.CreateTemp(dir, ".elastic-probe-*")
	if err != nil {
		return err
	}
	path := f.Name()
	defer func() {
		if path != "" {
			err = errors.Join(err, os.Remove(path))
		}
		if f != nil {
			err = errors.Join(err, f.Close())
		}
	}()
	if _, err := io.CopyN(f, rand.Reader, fileBytes); err != nil {
		return err
	}
	if err := f.Sync(); err != nil {
		return err
	}
	if err := parent.Sync(); err != nil {
		return err
	}
	if err := stage("file-written"); err != nil {
		return err
	}
	if err := os.Remove(path); err != nil {
		return err
	}
	path = ""
	if err := parent.Sync(); err != nil {
		return err
	}
	if err := stage("file-unlinked-open"); err != nil {
		return err
	}
	err = f.Close()
	f = nil
	if err != nil {
		return err
	}
	if err := parent.Sync(); err != nil {
		return err
	}
	return stage("file-closed")
}

func main() {
	if len(os.Args) != 2 && !(len(os.Args) == 3 && os.Args[2] == "--") {
		fmt.Fprintln(os.Stderr, "usage: elastic-probe DIR [--]")
		os.Exit(2)
	}
	if err := probe(os.Args[1], 256<<20, 64<<20, os.Stdin, os.Stdout); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
