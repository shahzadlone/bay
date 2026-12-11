package main

import (
	"bay.local/bay/internal/app"
	"errors"
	"flag"
	"fmt"
	"os"
	"os/exec"
)

func main() {
	if e := app.Run(os.Args[1:], os.Stdin, os.Stdout, os.Stderr); e != nil {
		if errors.Is(e, flag.ErrHelp) {
			return
		}
		fmt.Fprintln(os.Stderr, "bay:", e)
		var exit *exec.ExitError
		if len(os.Args) > 1 && os.Args[1] == "exec" && errors.As(e, &exit) && exit.ExitCode() > 0 {
			os.Exit(exit.ExitCode())
		}
		os.Exit(1)
	}
}
