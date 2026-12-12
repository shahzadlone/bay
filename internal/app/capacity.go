package app

import (
	"encoding/json"
	"errors"
	"os"
	"path/filepath"

	"bay.local/bay/internal/msb"
)

func (a *App) capacity(args []string) error {
	if len(args) != 1 {
		return errors.New("usage: bay capacity ID")
	}
	p, err := a.S.Load(args[0])
	if err != nil {
		return err
	}
	dir := filepath.Join(a.S.Root, "runtime")
	if _, err := os.Lstat(dir); errors.Is(err, os.ErrNotExist) {
		dir = a.S.Root
	}
	report := struct {
		Project string `json:"project"`
		Scope   string `json:"scope"`
		msb.Admission
	}{p.ID, "advisory cold-boot host snapshot; not a reservation or next-open lifecycle validation", msb.ColdBootAdmission(dir, p.Memory, p.CPUs, p.DiskSizeGiB())}
	if err := json.NewEncoder(a.Out).Encode(report); err != nil {
		return err
	}
	if !report.Admitted {
		return errors.New(report.Reason)
	}
	return nil
}
