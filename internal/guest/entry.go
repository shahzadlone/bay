package guest

import (
	"errors"
	"fmt"
	"os"
	"os/exec"
)

// Claim before executing: a controller crash between launch and receipt must
// never replay an arbitrary command. Resume the pane as a manual shell.
const receipt = stateDir + "/exec-started"

func clearEntry() error {
	e := os.Remove(receipt)
	if os.IsNotExist(e) {
		return nil
	}
	return e
}
func entrySession(args []string) error {
	if len(args) == 0 {
		return errors.New("missing entry argv")
	}
	f, e := os.OpenFile(receipt, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
	if os.IsExist(e) {
		fmt.Fprintln(os.Stderr, "Bay: previous entry already started; not replaying it. Manual shell.")
	} else {
		if e != nil {
			return e
		}
		if e = f.Sync(); e != nil {
			f.Close()
			return e
		}
		if e = f.Close(); e != nil {
			return e
		}
		c := exec.Command(args[0], args[1:]...)
		c.Stdin, c.Stdout, c.Stderr = os.Stdin, os.Stdout, os.Stderr
		e = c.Run()
		if e != nil {
			fmt.Fprintf(os.Stderr, "Bay: entry exited: %v. Manual shell.\n", e)
		} else {
			fmt.Fprintln(os.Stderr, "Bay: entry exited 0. Manual shell.")
		}
	}
	return replace(".", []string{"/bin/sh", "-i"})
}
