//go:build linux

package main

import (
	"encoding/json"
	"io"
	"os"
	"testing"
)

func TestReclaimStages(t *testing.T) {
	for _, disconnect := range []bool{false, true} {
		name := "complete"
		if disconnect {
			name = "disconnect-while-linked"
		}
		t.Run(name, func(t *testing.T) {
			dir := t.TempDir()
			ack, host := io.Pipe()
			events, out := io.Pipe()
			result := make(chan error, 1)
			go func() {
				result <- probe(dir, 1<<20, 128<<10, ack, out)
				out.Close()
				ack.Close()
			}()
			defer events.Close()
			defer host.Close()
			dec := json.NewDecoder(events)
			for _, stage := range []string{"before", "memory-held", "memory-released", "file-written", "file-unlinked-open", "file-closed"} {
				var e sample
				if err := dec.Decode(&e); err != nil {
					t.Fatal(err)
				}
				if e.Stage != stage || e.Total == 0 || e.Available > e.Free || e.Free > e.Total {
					t.Fatalf("invalid %s sample: %+v", stage, e)
				}
				entries, err := os.ReadDir(dir)
				if err != nil {
					t.Fatal(err)
				}
				var links uint64
				if stage == "file-written" {
					links = 1
				}
				if len(entries) != int(links) {
					t.Fatalf("%s: unexpected entries: %v", stage, entries)
				}
				if stage == "file-written" || stage == "file-unlinked-open" {
					if e.File == nil || e.File.Links != links || e.File.Size != 128<<10 || e.File.Allocated == 0 {
						t.Fatalf("%s: invalid open file: %+v", stage, e.File)
					}
				} else if e.File != nil {
					t.Fatalf("%s: unexpected open file", stage)
				}
				if disconnect && stage == "file-written" {
					host.Close()
					break
				}
				if _, err := io.WriteString(host, "\n"); err != nil {
					t.Fatal(err)
				}
			}
			if err := <-result; (err != nil) != disconnect {
				t.Fatalf("disconnect=%v: %v", disconnect, err)
			}
			entries, err := os.ReadDir(dir)
			if err != nil || len(entries) != 0 {
				t.Fatalf("cleanup: entries=%v err=%v", entries, err)
			}
		})
	}
}
