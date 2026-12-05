# Bobcat - the Lynxer and Wynxer IDE.
#
# One binary hosts both the native GUI and the terminal IDE:
#   bobcat          GUI when a display is available, otherwise the terminal IDE
#   bobcat --gui    force the GUI
#   bobcat --cli    force the terminal IDE

.PHONY: all help build release check test clean where

all: help

help:
	@echo "Bobcat IDE (terminal + GUI in one binary)"
	@echo "  make build      debug build of the bobcat binary"
	@echo "  make release    optimized build of the bobcat binary"
	@echo "  make check      cargo check for the whole workspace"
	@echo "  make test       run the workspace tests"
	@echo "  make clean      remove workspace build artifacts"
	@echo "  make where      print executable paths"

build:
	cargo build --workspace

release:
	cargo build --release --workspace

check:
	cargo check --workspace

test:
	cargo test --workspace

clean:
	cargo clean
	@rm -rf cli/target ide/target

where:
	@echo "Debug  : $(abspath target/debug/bobcat)"
	@echo "Release: $(abspath target/release/bobcat)"
