GO ?= $(if $(wildcard .build/toolchain/go/bin/go),$(CURDIR)/.build/toolchain/go/bin/go,go)
export GOCACHE ?= $(CURDIR)/.build/gocache
export GOTOOLCHAIN = local

.PHONY: build test check
build:
	mkdir -p bin
	CGO_ENABLED=0 $(GO) build -trimpath -o bin/ ./cmd/...

test:
	$(GO) test ./...

check:
	$(GO) vet ./...
