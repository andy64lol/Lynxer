# lynxer-rs (standalone Rust port)

`lynxer-rs/` is a from-scratch, pure-Rust implementation of the Lynxer
interpreter. It is intended as a drop-in replacement for the C++ `lynxer`
binary: same source files, same `lynxer.config`, same standard-library
wrappers and native modules, same CLI shape, diagnostics, output and exit
codes. It does not link, spawn or embed the C++ interpreter or `liblynxer`.

The C++ implementation in `lynxer/` stays the reference implementation and the
basis for the C++ packages. This page is a short guide to the Rust port; the
full, always-current work list is
[`lynxer-rs/TODO.md`](https://github.com/andy64lol/Lynxer/blob/main/lynxer-rs/TODO.md),
and its local guide is
[`lynxer-rs/README.md`](https://github.com/andy64lol/Lynxer/blob/main/lynxer-rs/README.md).

## Build and run

```sh
make buildRustLynxer                            # builds lynxer-rs/target/release/lynxer-rs
lynxer-rs/target/release/lynxer-rs program.lynx
```

The binary name is `lynxer-rs`. It accepts the same program arguments as the
C++ binary, including `--no-opt`, `--debug`, `--lint`, `--format`,
`--format-oneline`, `--emit-library`, `--install`/`--uninstall`, `--compile`,
`--build`/`--run` and `--list-stdlibs`. It additionally exposes `--check`,
`--tokens`, `--lsp` and a source debugger REPL for port diagnostics.

`--compile` embeds the program, its transitive imports and every `--include`
file into a copy of the Rust interpreter, producing one self-contained
executable: no C++ compiler, shim, shared runtime or DLL is required at run
time. The compiled program reports the executable path and its arguments as
argv.

## Verification

From the repository root:

- `make testRustLynxer` — the Rust unit and CLI test suite.
- `make checkRustLynxer` — builds both interpreters and runs
  `lynxer-rs/scripts/parity.py`, which replays every checked-in `.expected`
  fixture through both binaries and compares stdout, stderr and exit status
  byte-for-byte.
- `make diffRustLynxer` — generated-program differential testing against C++.
- `make fuzzRustLynxer` — fuzzes the interpreter, `--lint` and `--format`.
- `make benchRustLynxer` — startup and loop timings against C++.

Linux x86_64 currently reports `104 identical, 0 known-different, 0
unexpected, 0 stale allowlist entries`. CI runs parity on Linux amd64/arm64
and Windows amd64/arm64. The Windows report is a CI gate; its
`allowlist-windows.json` records only documented platform-only or
CI-environment differences (C++-Windows unsupported features that Rust
implements, Windows runtime artifacts missing a native module, and a
macroquad headless panic). Native-module tests are not skipped in CI: the
required `.so`/`.dll` files are built first.

## Architecture

The port reuses three Rust crates under `lynxer/rust/`: the lexer, the
config/message catalog, and the native-call engine (`lynxer_ffi_call`). The
interpreter, parser, AST, values, operators, builtins, module loader, native
module loader, diagnostics and CLI are implemented in `lynxer-rs/src/`. It
loads the same `lynxer/stdlib/*.so` files through the frozen
`lynxer_module_init_v1` ABI, so standard-library behavior comes from the same
backends as the C++ interpreter.

## Platforms and release

Linux and Windows on amd64 and arm64 are built and tested in CI. Windows
output matches C++ byte-for-byte after normalizing verbatim path prefixes and
using the OS loader error text; Rust flushes C stdio and sets binary
stdout/stderr mode to match C++ ordering and newline bytes. Real-host ARM64
fixture sign-off outside CI is still pending.

CI packages the Rust binary on its own as `lynxer-rs-<version>-<os>-<arch>`
(`.tar.gz` on Linux, `.zip` on Windows). See `install` for the C++ install
layout and `rust-migration` for the overall migration plan.
