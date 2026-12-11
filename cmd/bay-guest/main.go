package main

import (
	"bay.local/bay/internal/guest"
	"bay.local/bay/internal/policy"
	"bay.local/bay/internal/profile"
	"fmt"
	"os"
	"os/exec"
	"syscall"
)

func run() error {
	syscall.Umask(0077)
	if os.Geteuid() == 0 {
		for _, p := range []string{"/home/dev", "/work"} {
			if err := os.MkdirAll(p, 0700); err != nil {
				return err
			}
			if err := os.Chown(p, 1000, 1000); err != nil {
				return err
			}
		}
		exe, err := os.Executable()
		if err != nil {
			return err
		}
		cmd := exec.Command(exe, os.Args[1:]...)
		cmd.SysProcAttr = &syscall.SysProcAttr{Credential: &syscall.Credential{Uid: 1000, Gid: 1000, Groups: []uint32{1000}}}
		cmd.Stdin, cmd.Stdout, cmd.Stderr = os.Stdin, os.Stdout, os.Stderr
		cmd.Env = []string{"HOME=/home/dev", "USER=dev", "LOGNAME=dev", "SHELL=/bin/sh", "TERM=" + os.Getenv("TERM"), "PATH=/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin", "LANG=C.UTF-8"}
		return cmd.Run()
	}
	if len(os.Args) == 3 && os.Args[1] == "profile-apply" {
		return profile.ApplyGuestDigest(os.Stdin, "/home/dev", os.Args[2])
	}
	if len(os.Args) == 2 {
		switch os.Args[1] {
		case "profile-apply":
			return profile.ApplyGuest(os.Stdin, "/home/dev")
		case "relay":
			return policy.GuestRelay(nil)
		}
	}
	return guest.Run(os.Args[1:])
}
func main() {
	if err := run(); err != nil {
		fmt.Fprintln(os.Stderr, err)
		if e, ok := err.(*exec.ExitError); ok && e.ExitCode() > 0 {
			os.Exit(e.ExitCode())
		}
		os.Exit(1)
	}
}
