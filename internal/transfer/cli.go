package transfer

import (
	"errors"
	"flag"
	"fmt"
	"io"

	"bay.local/bay/internal/core"
	"bay.local/bay/internal/msb"
)

// Run dispatches transfer commands. Ciphertext is only published to a fresh
// regular-file name; a pipe cannot provide a durable, no-replace handoff.
func Run(store *core.Store, d *msb.Driver, args []string, out io.Writer) error {
	if len(args) == 0 {
		return errors.New("expected export, move or import")
	}
	cmd := args[0]
	fs := flag.NewFlagSet(cmd, flag.ContinueOnError)
	fs.SetOutput(io.Discard)
	var keyPath, archive, to, fork, prefix string
	var all bool
	fs.StringVar(&keyPath, "key", "", "private file containing exactly 32 random bytes")
	switch cmd {
	case "export", "move":
		fs.StringVar(&archive, "out", "", "new encrypted output path")
		if cmd == "move" {
			fs.StringVar(&to, "to", "", "destination owner ID")
		} else {
			fs.BoolVar(&all, "all", false, "all enrolled non-worker projects")
		}
	case "import":
		fs.StringVar(&fork, "fork", "", "independent new project ID")
		fs.StringVar(&prefix, "fork-prefix", "", "prefix for independent IDs")
	default:
		return fmt.Errorf("unknown transfer command %q", cmd)
	}
	if e := fs.Parse(args[1:]); e != nil {
		return e
	}
	if keyPath == "" {
		return errors.New("--key is required; plaintext transport is not supported")
	}
	if fs.NArg() != 1 && !all || all && fs.NArg() != 0 {
		return errors.New("expected one project ID or archive path, or export --all with no ID")
	}
	if cmd != "import" && (archive == "" || !all && !core.ValidID(fs.Arg(0))) {
		return errors.New("specify --out PATH and a valid project ID (or export --all)")
	}
	if cmd == "move" && to == "" {
		return errors.New("move requires --to DESTINATION_OWNER")
	}
	key, e := operatorKey(keyPath)
	if e != nil {
		return e
	}
	defer clear(key)
	if cmd == "import" {
		return importFrom(store, d, key, fs.Arg(0), fork, prefix, out)
	}
	if e = exportTo(store, d, key, fs.Arg(0), archive, to, all); e != nil {
		return e
	}
	_, e = fmt.Fprintln(out, archive)
	return e
}
