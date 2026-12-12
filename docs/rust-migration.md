# Rust migration plan

Lynxer's implementation is being moved from C++ to Rust incrementally. This
document is the plan: component boundaries, order, invariants and how each
slice is accepted. It is the tracked work behind `todo.md`'s "Migrate most
implementation code to Rust" item.

## Invariants (never break these)

- **Behaviour first.** A migrated component must produce byte-identical
  output for every existing fixture before it replaces the C++ version.
- **ABI stays frozen.** `native-module-abi.md` and the `--emit-library` C ABI
  are contracts. Migration may not change them; the Rust FFI crate (`rust/ffi`)
  already proves the pattern.
- **Platform support stays.** Linux/Windows on amd64/arm64, including MSYS2
  builds and the Linux-only syscall boundary.
- **The interpreter remains self-contained.** `--compile` still produces one
  executable with no Python or host runtime.
- **Both paths are tested during transition.** A ported component is added as
  a Rust crate with its own tests first, then compared against the C++ fixture
  output, then wired in behind the same CLI flag.

## Component boundaries

| # | Component | Current home | Target crate | State |
|---|-----------|--------------|--------------|-------|
| 1 | AST optimizer | `lynxer/optimizer.cpp` | `rust/optimizer` | **ported, not yet wired** |
| 2 | Config / message catalog | `lynxer/config.cpp` | `rust/config` | **ported, C ABI wired** |
| 3 | Lexer | `lynxer/lexer.cpp` | `rust/lexer` | **ported, C ABI wired** |
| 4 | Parser | `lynxer/parser.cpp` | `rust/parser` | planned |
| 5 | Type checker + linter | `lynxer/types.cpp`, `lint.cpp` | `rust/checker` | planned |
| 6 | Runtime / environment | `lynxer/runtime.cpp`, `ast.cpp` | `rust/runtime` | planned |
| 7 | Builtins | `lynxer/builtins.cpp` | `rust/builtins` | planned |
| 8 | CLI + project commands | `lynxer/shell.cpp` | `rust/cli` | planned |

Stdlib backends are already Rust (`lynxer/rust/`); they are not part of this
migration. The C ABI engine (`rust/ffi`) is the reference for how Rust code is
linked into the C++ host today.

## Order and acceptance

1. **Pure, side-effect-free passes first** — optimizer, then config parsing.
   These have no OS or ABI surface and can be compared directly against the
   C++ results on the existing fixtures.
2. **Front end next** — lexer and parser, behind a fixture-diff test that runs
   both implementations over `syntax.lynx` and every `lynxer/examples/*.lynx`.
3. **Runtime last** — environment, builtins, then the CLI. This keeps the
   stateful and platform-specific code for the end, when the pure layers are
   already proven.

A slice is accepted when:
- `cargo test -p <crate>` passes;
- its output matches the C++ implementation on the shared fixture set;
- `make testLynxer` still passes with the C++ path active; and
- any new CLI flag (`--no-opt`, etc.) behaves identically.

## Slice 1: the optimizer

`rust/optimizer` ports the semantics of `optimizeExpression`,
`optimizeStatementList` and `OptimizationStats`. It deliberately keeps the
same restrictions as the C++ pass:

- fold only expressions built entirely from literals;
- simplify constant `and`/`or`;
- drop branches whose condition is a constant;
- **never** apply `x + 0 -> x` or `x * 1 -> x`. Lynxer is dynamically typed,
  `+` may concatenate strings, and arithmetic raises on non-numeric operands —
  dropping an operand could change a value or swallow a runtime type error.

It is a library with unit tests today. Wiring it into the interpreter means
calling it through the same FFI pattern as `rust/ffi` and gating it with
`--no-opt`; that is the next slice, not part of this one.

## Slices 2 and 3: config and lexer

`lynxer/rust/config` ports key/value parsing, unescaping, message formatting,
defaults and Arch-package detection to Rust. `lynxer/rust/lexer` ports the
token stream byte-for-byte: identifiers, numbers, strings, chars,
`inter"..."` and printf-interpolated strings, delimited comments, compound
operators, line/column and byte ranges. Both expose C ABIs and are linked as
staticlibs into the interpreter.

The C++ paths remain authoritative by default. Set `LYNXER_RUST_CONFIG=1` or
`LYNXER_RUST_LEXER=1` to route through the Rust slices. `make checkRustSlices`
runs both against the C++ implementation on every example fixture: currently
**160 match, 0 mismatch, 3 timeout** (the timeouts are server fixtures).

## The standalone Rust port

`rust-lynxer/` is the independent Rust interpreter and toolchain. Its status
and remaining work live in [`rust-lynxer/TODO.md`](../rust-lynxer/TODO.md).
Harnesses:

- `make checkRustLynxer` — `rust-lynxer/scripts/parity.py`, replaying every checked-in
  fixture through both binaries.
- `make diffRustLynxer` — `rust-lynxer/scripts/differential.py`, generating random
  valid programs and comparing stdout/stderr/exit against C++.
- `make fuzzRustLynxer` — `rust-lynxer/scripts/fuzz_parser.py`, mutating inputs for the
  interpreter, `--lint`, and `--format`.
- `make benchRustLynxer` — `rust-lynxer/scripts/bench.py`, startup/loop timings.
- `make stageRustLynxer` — builds both interpreters and copies `liblynxer` and
  `lynxer.config` beside the Rust binary so it can drive the C++ tools without a
  separate `lynxer` executable.
- `make distRustLynxer` — `rust-lynxer/scripts/bundle.py`, packages the Rust
  binary with `liblynxer`, the config, the stdlib modules and the public headers
  into `dist/lynxer-rust-<version>-<os>-<arch>.tar.gz` (`.zip` on Windows).
  CI uploads that bundle for every target and the release job publishes it.

When a C++ `liblynxer.so`/`lynxer.dll` is installed the Rust CLI calls the
tooling commands (`--debug`, `--lint`, `--format`,
`--validate-executeable`) in-process through `lynxer/tool_abi.h`, so the C++
implementations are reused without a separate `lynxer` executable. If only a
C++ `lynxer` binary is on the search path it spawns that instead; `--lsp` is
always the Rust server because the C++ shell has no `--lsp` mode. Set
`LYNXER_RUST_NO_DELEGATE=1` to force the built-in Rust implementations, which
is what the fuzz/differential harnesses do.
