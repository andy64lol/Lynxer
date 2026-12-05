# Development targets for the GUI IDE library.
#
# The executable is the unified `bobcat` binary built by the workspace root:
# `make -C .. build` produces ../target/{debug,release}/bobcat.

.DEFAULT_GOAL := help

REPO_ROOT  := ../..
LYNXER_EXE := $(if $(filter Windows_NT,$(OS)),lynxer.exe,lynxer)
LYNXER_BIN := $(REPO_ROOT)/lynxer/$(LYNXER_EXE)

.PHONY: help all build release run check clean where check-lynxer lynxer deps

help:
	@echo "Bobcat GUI IDE library"
	@echo ""
	@echo "  make build / all   Build the library"
	@echo "  make release       Build the library in release mode"
	@echo "  make run           Build and launch the unified binary with --gui"
	@echo "  make check         Type-check with cargo check"
	@echo "  make clean         Remove build artifacts"
	@echo "  make deps          Verify all runtime dependencies"
	@echo "  make check-lynxer  Verify the Lynxer interpreter is usable"
	@echo "  make lynxer        Build the Lynxer interpreter from the repo root"
	@echo "  make where         Print absolute paths of outputs + Lynxer"
	@echo ""
	@echo "The unified executable lives at ../target/{debug,release}/bobcat."

all: build

check-lynxer:
	@if [ -f "$(LYNXER_BIN)" ]; then \
		bin="$(LYNXER_BIN)"; \
	elif command -v lynxer >/dev/null 2>&1; then \
		bin="$$(command -v lynxer)"; \
	else \
		echo "error: Lynxer interpreter not found at $(abspath $(LYNXER_BIN))"; \
		echo "       build it with 'make lynxer' (or 'make build' in the repo root),"; \
		echo "       or pick the executable with the IDE's 'Set Lynxer' button."; \
		exit 1; \
	fi; \
	"$$bin" --version >/dev/null 2>&1 || { \
		echo "error: '$$bin' exists but 'lynxer --version' failed."; \
		echo "       point the IDE at a working interpreter with 'Set Lynxer'."; \
		exit 1; \
	}; \
	echo "OK: Lynxer found ($$bin)"

lynxer:
	$(MAKE) -C $(REPO_ROOT) build
	@echo "OK: Lynxer built at $(abspath $(LYNXER_BIN))"

deps: check-lynxer
	@echo "OK: all runtime dependencies present."

build:
	cargo build
	@echo "OK: Bobcat GUI library built."

release:
	cargo build --release
	@echo "OK: Bobcat GUI library built (release)."

run: build check-lynxer
	../target/debug/bobcat --gui

check:
	cargo check

clean:
	cargo clean

where:
	@echo "Bobcat build outputs:"
	@echo "  Debug binary   : $(abspath ../target/debug/bobcat) --gui"
	@echo "  Release binary : $(abspath ../target/release/bobcat) --gui"
	@echo "  Lynxer (dep)   : $(abspath $(LYNXER_BIN))"
