# Rust Lynxer port — TODO

`lynxer-rs/` is a from-scratch Rust implementation of the Lynxer
interpreter. It is a **strict** port: syntax it does not implement fails with
an explicit `the Rust port does not implement ... yet` error instead of running
with different semantics. Everything below is the remaining work.

```bash
cd lynxer-rs
cargo build --release          # target/release/lynxer-rs
cargo test                     # unit tests + end-to-end tests
cargo run -- ../lynxer/examples/hello.lynx
cargo run -- --tokens <file>   # port tooling: token stream
cargo run -- --ast <file>      # port tooling: syntax tree
```

## Priority: native machine-code `--compile` (parity with C++ Lynxer)

Same target as C++: replace bundle-the-interpreter `--compile` with direct native machine-code generation (x86-64/AArch64), keeping C++/Rust parity.

- [x] Port compiler IR (instructions/functions/blocks/module dump) to Rust. (`src/compiler_ir.rs`)
- [x] Port AST -> IR lowering (M1 subset) to Rust. (`src/compiler_pipeline.rs`)
- [x] Add `--emit-ir` to `lynxer-rs`. (`src/main.rs`)
- [x] Port IR optimizations (const fold, DCE, block simplify). (`src/compiler_opt.rs`)
- [~] Keep IR/output parity tests between C++ and Rust compilers. (hello/fold/branch/fn-call cases match; broader parity harness still needed)
- [x] M2 x86-64 native hello world (ELF64 + minimal codegen + `--compile-native`). (`src/compiler_elf.rs`, `src/compiler_codegen_x86_64.rs`)
- [x] Step 3 x86-64 backend parity with C++ (encoder, regalloc r12-r15/rbx+spill, stack frame, i64 arith/cmp, cbr/jmp, SysV calls/ret, rodata strings+i64 print, entry point).
- [x] Step 4 AArch64 backend parity with C++ (encoder, regalloc x19-x28+spill, frame+LR save, i64 arith/cmp, b/b.cond, AAPCS64 calls/ret, rodata+i64 print, entry point, `--arch aarch64`).
- [x] Minimal Windows x64 PE (.exe) generation parity (`compiler_codegen_win_x86_64.rs`, `--arch windows-x64`).
- [x] Minimal Windows ARM64 PE (.exe) generation parity (`compiler_codegen_win_aarch64.rs`, `--arch windows-arm64`).
- [ ] Follow C++ phases (ELF/PE hardening, runtime compatibility, CLI integration, tests, release).

## Active

| Layer | Code | Notes |
| --- | --- | --- |
| Lexer | `lynxer/rust/lexer` (path dependency) | Already a fixture-parity port of `lexer.cpp`; reused unchanged |
| Messages/config | `lynxer/rust/config` (path dependency) | Same `lynxer.config` source as the C++ shell |
| Native calls | `lynxer/rust/ffi` (path dependency) | `libffi`-backed `lynxer_ffi_call`; also built as an `rlib` so the port can call it directly |
| Modules | `src/module.rs`, `src/native.rs` | Source path resolution and `lynxer_module_init_v1` loading of the same `stdlib/*.so` files |
| Builtins | `src/builtins.rs` | String/list/tuple/numeric builtins with C++ error text |
| AST + parser | `src/ast.rs`, `src/parser.rs` | Recursive descent mirroring `parser.cpp` precedence |
| Values + operators | `src/value.rs`, `src/ops.rs`, `src/types.rs` | `applyBinary`, `applyUnary`, `convertForType`, `to_chars` float formatting |
| Interpreter | `src/interp.rs` | Frame stack with the C++ environment's dynamic lookup |
| Diagnostics | `src/error.rs` | Same message → code mapping, `LE###` table read from `lynxer/errorcodes.txt`, `help:` tips |
| CLI | `src/main.rs` | Subset of the C++ shell |

Parity is enforced by `parity.py`: the `.expected` fixtures are compared
byte-for-byte (stdout, stderr and exit status) against `lynxer/lynxer`.
`allowlist.json` is for known divergences only (currently empty). A fixture
that starts passing is reported so its entry can be removed, and an unlisted
failure fails the harness. Arch-specific wrong-arch syscall fixtures are
handled automatically by the harness. Run `make checkRustLynxer` to build both
interpreters and run it.

## Goals

- [x] Make `lynxer-rs` a drop-in replacement for the C++ `lynxer` interpreter on supported platforms (same CLI behavior, exit codes, stdout/stderr, and diagnostics for supported features). Parity harness green and CI-gated on Linux+Windows amd64/arm64 (104 identical, 0 known-different, 0 unexpected, 0 stale allowlist).
- [~] Reach packaging/release parity so Rust Lynxer can ship as a primary artifact (Arch/AUR, Windows installer, manifests, install layout, artifact naming). CI builds/packages Rust Lynxer on Linux/Windows amd64+arm64; remaining: ARM64 real-host manual sign-off and ongoing install/layout polish.
- [x] Preserve compatibility with existing `.lynx` programs and native stdlib/modules (`.so`/`.dll`) where the runtime contract allows.

Notes: Windows and Linux parity are CI gates on amd64/arm64 with both allowlists
empty (104 identical fixtures, 0 unexpected, 0 stale). Fixes included:
`\\?\` path prefixes, Windows `LoadLibraryExW` error detail, typed FFI
value marshalling, mixed C/Rust stdio ordering + binary mode, the POSIX-builtin
gate that mirrors the Windows C++ build's unsupported/unknown functions,
C++'s `/`-only source-directory rule and generic module display paths, and
a portable screenshot path in the GUI fixture. ARM64 real-host fixture
sign-off outside CI is still pending.

## What runs today

- `fn` declarations (and the deprecated `func` / `global` spellings with a
  warning), parameters with types and defaults, `-> type` / `: type` returns.
- `setup()` / `main()` lifecycle, `overrideMain()`, the missing-`setup`
  warning, shared top-level scope, dynamic caller-frame lookup.
- Declarations (including `const` and fixed-width ranges), assignment and
  compound assignment, `return`, `if`/`elif`/`else` (and `else if`).
- `while`, C-style `for`, range `for`, `doWhile`, `iterate`, `forever`,
  `break`, `continue`, `restart`.
- Full operator set and precedence: keyword and symbolic spellings, `is`/`isnt`,
  `and`/`or` short-circuit, bitwise/shift, `**`, `/%`, unary `not`/`-`/`bitnot`.
- Literals: int, float, string, char, `true`/`false`/`none`, lists, tuples,
  typed elements (`[int 1, int 2]`, `(int 1, int 2)`), `any`/scalar coercions,
  and interpolated strings (`inter"..."`, `printf`/`printlnf`).
- `switch`/`case`/`default` with literal matching, `_`/name binding, and list
  or tuple destructuring.
- `try`/`catch`/`finally` with `catch (str e)`, named/`LE###` code selectors,
  catch-all clauses, `raise()`, `exceptionInfo()` and `exceptionCode()`.
- Builtins: the full `builtins.cpp` table, including print/input/conversion,
  ownership/borrowing, lists/tuples/strings, managed memory/filesystem/
  process/sockets/async/FFI/native-module/thread/sync, `sound*`, and
  `bundledFile`/`bundledFiles`.
- Source modules: `import`, `importAs`, `importAll`, module namespaces,
  `module.value` field access, `global.` calls, persistent module state,
  project modules (`modules/<name>/module.toml`) and the stdlib search order.
- Vargroup declarations and nested typed fields, including compound assignment.
- Native modules: loads the same `lynxer/stdlib/*.so` files as the C++
  interpreter via `lynxer_module_init_v1`, registers their functions,
  constants and types, and calls them through `lynxer_ffi_call`.
- Nested functions registered under dotted names (`parent.child.grandchild`),
  with the caller's frames visible for captures.
- Named nested `lambda` declarations and deprecated `local` declarations.
- First-class functions and closures, including independent mutable captures.
- Nested `async` declarations, `await` passthrough expressions, and function
  codeblock parameters with inline or named blocks (`exec` and codeblock values).
- Ownership and borrowing builtins (`varTransfer`, `varBorrow`,
  `varBorrowMutate`, `varSwapAll`, `varSwapVal`, `varEndBorrow`, `unshare`,
  `borrowing`, and `beingBorrowed`), including moved/borrowed access checks.
- Templates with typed constructor parameters, initialized fields,
  `build ... named` construction, and typed receiver methods using `this`.
- Typed vargroups with nested field reads/writes and compound assignment.
- Enums with typed payloads, variant field access, and `switch` destructuring.
- Struct declarations, positional construction, typed fields, and assignment.
- Basic deprecated classes with fields, `init()` constructors, and receiver
  methods.
- Local variadic token macros, caller-supplied codeblocks, and recursive
  expansion, including `pub macro` definitions imported from source modules.
- Export declarations with parse-time C ABI signature and type compatibility
  checks; `--emit-library` emits a C++ shim over the Rust embedding runtime.
- Diagnostics: `LE###` codes, source snippet with caret, `help:` tips, parser
  warnings, the exact C++ error text for the implemented checks.

## 7. Tools and diagnostics

      type mismatch hints, conversion warnings
      semantically neutral (wired into Rust execution path with
      `--no-opt`/`LYNXER_OPT_REPORT`; the pass now mirrors the C++ AST node
      optimizer: literal truthiness for `if`/`while` rewrites, `iterate` pruning,
      `and`/`or` short-circuits including deprecated `&&`/`||`, unary folding via
      `apply_unary` for all non-deprecated literals, binary folding via
      `apply_binary`, function parameter default folding, nested functions,
      class/template methods and field initializers).
- [~] Debugger: breakpoints, step, frames, locals
      (pure-Rust interactive `--debug` supports step/next/continue/backtrace/
      locals/break/delete/breaks/print/list/out/finish plus `frame <n>`
      selection, `detach` (continue instead of exiting), clearing all
      breakpoints, expression `print`/`eval` in the selected frame, and
      expression watches (`watch`/`unwatch`/`watches`). CLI tests drive frame
      selection, detach, expression print and expression watches; richer C++
      prompt formatting/source mapping remains to match).
- [~] LSP: diagnostics, completion, hover, definition, references
      (Rust fallback `--lsp` server now ports the C++ `lynxer/lsp.py`
      implementation into the Rust counterpart: declaration scanning
      (`fn`/`global`/`func`/`local`/`lambda`/`async`, `template`/`class`/
      `struct`/`enum`, `build ... named`, const-assignment forms), diagnostics
      publish with `source`/`code`/severity (parser errors + lint warnings via
      the Rust error/lint modules), completion (keywords + types + declared
      signatures + builtins with text edits and prefix filtering), hover
      (markdown code-fence signature + documentation/builtin hint), definition
      (single-match location response, array otherwise), references (whole-word
      scan across every open document), rename edits, workspace symbols,
      document symbols, initialize capabilities, didOpen/didChange/didSave/
      didClose with document versions, including incremental range edits.
      CLI tests drive rename, references, workspace symbols, hover and
      incremental sync). The server is pure Rust and indexes workspace `.lynx`
      files from `rootUri` for definition/references/rename/workspace symbols,
      refreshing on `workspace/didChangeWatchedFiles`. Remaining: richer
      completion ranking.
      from `lynxer/errorcodes.txt`; keep that as the single source

## 8. Platforms and packaging

- [~] Windows: path separator, `SearchPath`, console/UTF-8 handling, DLL
      runtime collection, installer payload, MSVC native-module checks
      (Rust uses std::path; Windows console set to UTF-8 at startup; DLL/runtime
      packaging remains handled by existing C++ release pipeline; a non-blocking
      Rust/C++ parity report runs on Windows amd64/arm64, hard-gate triage pending)
- [~] Linux arm64: build and run the ARM64 fixtures on an arm64 host
      (`ubuntu-24.04-arm` builds/tests and runs parity; explicit ARM64 fixture
      sign-off remains)
      (Makefile supports `RUST_LYNXER_TARGET` / `CARGO_TARGET_*`/RUSTFLAGS; full
      release cross-matrix still follows C++ pipeline)
      Homebrew/Scoop manifests) or replace the C++ binary entirely
      (Rust binary is built by Makefile/CI; packaging can ship `lynxer-rs`
      alongside/through existing release artifacts)
      `checkRustLynxer`, `lintRustLynxer`, `cleanRustLynxer`
      Linux, and building/testing it on Windows

## Done

- 1. Front end
- 2. Values and runtime
- 3. Builtins (port the rest of `builtins.cpp`, ~7000 lines)
- 4. Modules and the standard library
- 5. Interpreter embedding and exports
- 6. CLI parity (`src/main.rs` vs `shell.cpp`)
- 9. Parity harness
- 10. Parity

## Known divergences / intentional limitations

Fixture-level parity is currently clean (`allowlist.json` is empty). The items
below are remaining limitations or intentional implementation differences that
are not currently captured by the fixture harness (or are by-design):

- Real host page protection is not applied to Vec-backed managed allocations;
  `memoryProtect` modes are enforced at the managed-access layer instead.
- Cooperative threads use deterministic interpreter-lock scheduling: callbacks
  run at a join/await point rather than on a concurrently executing OS thread
  (not preemptive OS-thread parity).
- Native `--compile` produces a self-contained native executable by appending
  the archive to a copy of the interpreter. The result needs no C++ compiler,
  generated shim, shared runtime library or sidecar DLL on any platform, and
  embedded modules/assets are materialised by the same archive runner the C ABI
  uses. This keeps `--compile` pure Rust and fixes the Windows ARM64 toolchain
  mismatch.
- The library API (`execute_source`/embedding helpers) uses process
  stdin/stdout; Unix hosts have fd-level capture helpers
  (`execute_source_captured*`) for stdin/stdout/stderr, but there is no portable
  non-Unix capture path or custom sink callback yet.
- `--debug`, `--lint`, `--format` and `--validate-executeable` prefer the C++
  implementation through the in-process `liblynxer` tool ABI
  (the old C++ ABI delegation was removed; `lynxer-rs` is pure Rust).
  installed they fall back to spawning a C++ `lynxer` binary, then to the Rust
  implementations. `--lsp` is never delegated: the C++ shell has no `--lsp`
  mode (its server is `lynxer/lsp.py`), so the Rust port is authoritative.
- The optimizer mirrors the C++ AST node pass (literal folds, truthy/falsy
  branch rewrite, dead loops, parameter defaults); it intentionally makes the
  same conservative choices as C++ (no integer `**` folding, deprecated
  operators reach the runtime except the C++ short-circuit cases).

## Missing features / remaining work

      elimination beyond obvious dead `if`/loop branches, semantics-preserving
      coverage across statement/expression forms, parity tests). The Rust pass
      mirrors the C++ rewrites: constant folding reuses the runtime's own
      `apply_unary`/`apply_binary` (mixed int/float, strings, bitwise agree with
      evaluation), `and`/`or` short-circuit folds including deprecated `&&`/`||`,
      other deprecated spellings are left for the runtime LE012 warning,
      `-i64::MIN` and integer `**` are not folded, literal truthy/falsy `if`
      conditions splice/prune arms, falsy literal `while` loops and non-positive
      `iterate` loops vanish, parameter defaults are folded, and nested
      functions plus class/template fields and methods are traversed. Unit tests
      cover each rewrite.
- [~] Full `--debug` parity (richer command set/UX, better breakpoint/source
      mapping, stable behavior tests). Rust debugger supports
      step/next/continue/backtrace/frame selection/locals/print/list/break/
      delete/breaks/detach, expression print/eval, expression watches
      (`watch`/`unwatch`/`watches`), and a source dump; remaining: richer
      C++-level command set/UX and source mapping.
- [~] Full `--lsp` parity (richer completion/hover). Rust LSP supports hover
      with declared signatures, definition, references, document symbols,
      completion, `textDocument/rename`, `workspace/symbol`, and
      `textDocument/formatting`; Content-Length header parsing is
      case-insensitive; definition/references/rename search across open
      documents and workspace `.lynx` files indexed from `rootUri`; didChange
      applies full and incremental (`contentChanges` ranges, UTF-16 aware)
      updates. The workspace index refreshes on `workspace/didChangeWatchedFiles`
      notifications. Remaining: richer completion ranking.
      archive in a copy of the interpreter, so the output is self-contained on
      every platform with no C++ compiler, shim, shared runtime or sidecar DLL
      required; requested exit codes are preserved. CLI tests cover
      `--compile --include`, positional output names, `--build/--run` and
      requested exit propagation.
- [~] Full config/message parity for every remaining Rust-only literal CLI/error
      message through `lynxer.config`. Most CLI literals in `main.rs` now go
      through `config.get`/`config.format` (with unchanged defaults); a few
      Rust-only error strings elsewhere remain. Progress: `--compile` success
      line uses `status.compile_ok`; `--init` mirrors C++ output; REPL banner/help
      and IDE/startup arg errors now use config keys; `--compile`/`--emit-library`
      argument errors, positional output names, missing exports and `--debug`
      source errors match the C++ shell. `--list-stdlibs` now resolves the
      bundled stdlib beside the executable (or `LYNXER_STDLIB`) instead of the
      working directory, and imports honour `LYNXER_STDLIB` as the final
      bundled fallback like C++.
      C++ `lynxer/interrupt.cpp` installation (`sigaction` with `sa_flags = 0`,
      deliberately no `SA_RESTART`, so a blocking read returns EINTR) and the
      interrupt flag is checked during statement execution and exposed through
      the host `interrupted` callback. Native-module `request_exit` calls now
      record the first encoded status in shared process state, unwind execution
      at statement/native-call boundaries without printing a diagnostic, and
      the CLI returns the requested status and clears it like the C++ shell's
      `ExitControl`/`clearExitRequest`. A thread-local native-thread-callback
      suppression state machine prevents worker callbacks from stealing a
      pending exit from the main thread; unit tests cover unwind, clearing and
      suppression.
- [~] Linux arm64 real-host verification/CI run for ARM64 fixtures. Linux arm64 CI runs build/test and Rust/C++ parity (`build-linux`/`build-lynxer-rs-linux` on `ubuntu-24.04-arm`); still needs explicit ARM64 fixture sign-off and any arm64-only fixture coverage gaps.
- [~] Full release cross-matrix/package parity for the Rust binary (Arch, Inno
      Setup, Homebrew/Scoop manifests, artifact naming/install layout).
      `make distRustLynxer` and CI now ship a pure-Rust `lynxer-rs` binary on
      Linux/Windows amd64/arm64 and include `stdlib/*.lynx`, native modules when
      present, and `lynxer.config`. Runtime stdlib search also checks
      `lib/lynxer-rs/stdlib`. `--install` now writes the same self-contained
      layout under a prefix, and `publish-aur.sh` stages `lynxer-rs-bin`.
      Windows installer manifests and full cross-matrix artifact naming remain.
- [~] Embedding API I/O sinks (custom stdin/stdout/stderr or capture hooks) for
      tests/hosts embedding `lynxer-rs`. Added Unix fd-level capture API
      (`execute_source_captured`, `execute_source_captured_with_input`,
      `execute_source_captured_from`, `execute_source_captured_from_with_input`)
      with stdin/stdout/stderr redirection. Non-Unix builds now have API stubs that
      return a clear unsupported diagnostic; still needs a real Windows/portable capture path.
- [~] Broader parity beyond checked-in fixtures (more fuzz seeds/corpora,
      differential runs on real programs, platform-specific fixture coverage).
      Added `lynxer-rs/scripts/differential.py` (generated-program differential runs,
      `make diffRustLynxer`) which already caught and fixed an optimizer bug
      where a literal-`true` `elif` discarded preceding branches. Native module
      loading now falls back across `.so`/`.dll`/`.dylib` suffixes for Windows
      compat. Local differential runs: 130 generated programs, 0 divergences.
      Still needs larger/real-program corpora and arm64/platform-specific coverage.
