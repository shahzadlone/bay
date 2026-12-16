GO ?= $(if $(wildcard .build/toolchain/go/bin/go),$(CURDIR)/.build/toolchain/go/bin/go,go)
export GOCACHE ?= $(CURDIR)/.build/gocache
export GOTOOLCHAIN = local

BINDIR ?= bin
.DEFAULT_GOAL := build

.PHONY: build test check release-check rust-package
rust-package:
	sh scripts/rust-package.sh

build:
	mkdir -p "$(BINDIR)"
	CGO_ENABLED=0 "$(GO)" build -trimpath -o "$(BINDIR)/" ./cmd/...

test:
	"$(GO)" test $(TESTFLAGS) ./...

check:
	"$(GO)" vet ./...

release-check:
	sh scripts/release-check.sh "$(GO)"
