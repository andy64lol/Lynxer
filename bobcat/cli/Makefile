# Development targets for the terminal IDE library.
#
# The executable is the unified `bobcat` binary built by the workspace root:
# `make -C .. build` produces ../target/{debug,release}/bobcat.

.PHONY: all help build release check test clean run where

all: help

help:
	@echo "Bobcat terminal IDE library"
	@echo "  make build     build the library"
	@echo "  make release   build the library in release mode"
	@echo "  make check     cargo check"
	@echo "  make test      run the library tests"
	@echo "  make run FILE=file.lynx   build and launch the unified binary with --cli"
	@echo "  make clean     cargo clean"
	@echo "  make where     print the unified binary paths"

build:
	cargo build

release:
	cargo build --release

check:
	cargo check

test:
	cargo test

clean:
	cargo clean

run:
	$(MAKE) -C .. build
	../target/debug/bobcat --cli $(FILE)

where:
	@echo "$(abspath ../target/debug/bobcat) --cli"
	@echo "$(abspath ../target/release/bobcat) --cli"
