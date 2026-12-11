package main

import (
	"fmt"
	"os"
	"strconv"

	"bay.local/bay/internal/sessionmap"
)

func main() {
	if err := sessionmap.Run(os.Args[1:]); err != nil {
		// Errors can include paths supplied by a portable file or the filesystem.
		s := strconv.QuoteToASCII(err.Error())
		fmt.Fprintln(os.Stderr, "session-map:", s[1:len(s)-1])
		os.Exit(1)
	}
}
