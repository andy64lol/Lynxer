# lynxer-rs — the standalone Rust Lynxer interpreter

`lynxer-rs` is a from-scratch, pure-Rust implementation of the Lynxer
interpreter. It is a drop-in replacement for the C++ `lynxer` binary: the same
`program.lynx`, the same `lynxer.config`, the same standard-library wrappers and
native `.so`/`.dll` modules, the same CLI shape, diagnostics, output and exit
codes. It does **not** wrap, spawn or link the C++ interpreter, and it does not
embed `liblynxer`.

The C++ implementation in [`../lynxer`](../lynxer) remains the reference
implementation and the basis for the Bobcat/Wynxer and Arch packages. The Rust
port is built and released as its own bundle (`lynxer-rs-<version>-<os>-<arch>`.
`.tar.gz` on Linux, `.zip` on Windows).

## Quick start

```sh
# Build the binary (release output: target/release/lynxer-rs)
cargo build --release

# Run a program, with the repository root as the working directory so the
# example's relative imports resolve
cd ..
lynxer-rs/target/release/lynxer-rs lynxer/examples/hello.lynx

# Port-only inspection tools
lynxer-rs/target/release/lynxer-rs --tokens program.lynx
lynxer-rs/target/release/lynxer-rs --ast program.lynx
lynxer-rs/target/release/lynxer-rs --check program.lynx
```

From the repository root the Makefile provides the same operations:

```sh
make buildRustLynxer    # build target/release/lynxer-rs
make testRustLynxer     # cargo test (unit + CLI tests)
make checkRustLynxer    # build both interpreters and run the parity harness
make diffRustLynxer     # generated-program differential test against C++
make fuzzRustLynxer     # fuzz the interpreter, --lint and --format
make benchRustLynxer    # startup/loop timings against C++
make distRustLynxer     # bundle for release
```

## CLI

The binary is named `lynxer-rs` (the C++ binary is `lynxer`). Run it with
`--help` for the full list. The supported surface is:

- Run a program: `lynxer-rs file.lynx`, optionally with `--no-opt`.
- Project scaffolding: `--init [name]`, `--build`, `--run`.
- Analysis/formatting: `--lint`, `--check`, `--ast`, `--tokens`, `--format`,
  `--format-oneline`.
- Debugging/tools: `--debug file.lynx [args...]`, `--lsp`, `--list-stdlibs`,
  `--validate-executeable`.
- Distribution: `--compile <a.lynx> [--include <file>] [-o <name>]` produces
  one self-contained executable (the program and every embedded source, native
  module and data file are appended to a copy of this interpreter). No C++
  compiler, shim, shared runtime or DLL is needed to run it.
- `--emit-library` and `--install`/`--uninstall` keep the same behavior as the
  C++ binary, using the same native ABI and install layout.
- `--gui-ide` / `--cli-ide` launch the Bobcat IDEs.

`--check`, `--tokens`, `--lsp` and `--repl` are port additions and are not in
the C++ help output.

## Layout

| Path | Purpose |
| --- | --- |
| `src/main.rs` | CLI, project commands, executable embedding, install/layout |
| `src/lib.rs` | Archive runner, embedded payload handling, exit requests |
| `src/interp.rs` | Frame stack, statements/expressions, debugger, native loading |
| `src/parser.rs`, `src/ast.rs`, `src/lexer`-adjacent code | Front end (the lexer itself is the shared `lynxer/rust/lexer` crate) |
| `src/module.rs`, `src/native.rs`, `src/ffi.rs` | Module resolution, native `.so`/`.dll` loading, typed-value FFI marshalling |
| `src/builtins.rs`, `src/value.rs`, `src/ops.rs`, `src/types.rs` | Builtins, values, operators and conversions |
| `src/error.rs` | `LE###` diagnostics and `help:` tips from `lynxer/errorcodes.txt` |
| `src/stdlib/` | Lynxer-level stdlib wrappers used by the port |
| `scripts/parity.py` | Byte-for-byte C++/Rust fixture comparison (Linux and Windows) |
| `scripts/differential.py`, `scripts/fuzz_parser.py`, `scripts/bench.py` | Additional comparison harnesses |
| `allowlist.json`, `allowlist-windows.json` | Known divergences (Linux allowlist is empty) |
| `TODO.md` | Full status, architecture and remaining work |

The port shares the lexer, config/message catalog and native-call engine with
the C++ tree through path dependencies under `lynxer/rust/`. Those are Rust
crates in this repository, not a C++ bridge: the interpreter itself is entirely
Rust.

## Parity and tests

```sh
cd ..
python3 lynxer-rs/scripts/parity.py
```

The harness runs every `lynxer/examples/*.lynx` fixture that has a `.expected`
file through both binaries and compares stdout, stderr and exit status. Linux
x86_64 currently reports `104 identical, 0 known-different, 0 unexpected, 0
stale allowlist entries`. CI runs the same comparison on Linux amd64/arm64 and
on Windows amd64/arm64; the Windows report is a CI gate with a documented
platform-only allowlist (`allowlist-windows.json`).

Native stdlib tests are not skipped: CI builds the required `.so`/`.dll`
modules, and locally you can build them with `make buildStdlib` (Linux) before
running the Python harnesses.

## Platform notes

- **Linux/Windows, amd64/arm64** are built and tested in CI.
- On Windows the interpreter matches C++ stdout/stderr byte-for-byte: C stdio
  is flushed around host output and set to binary mode, Windows verbatim
  `\\?\` path prefixes are stripped from diagnostics, and native load failures
  report the OS loader message.
- Some Windows-only differences are intentionally allowlisted: the Windows C++
  build marks certain builtins as unsupported while the Rust port implements
  them, and a few artifacts (for example `sys.so` in the Windows runtime
  bundle) are not shipped by the C++ package. See `TODO.md` for the exact list.
- Real-host ARM64 fixture sign-off outside CI is still pending.

## Status and limitations

The port is a strict port: unsupported syntax fails with an explicit error
instead of silently changing behavior. The detailed, always-current status is
[`TODO.md`](TODO.md); the broader migration plan is
[`../docs/rust-migration.md`](../docs/rust-migration.md).
