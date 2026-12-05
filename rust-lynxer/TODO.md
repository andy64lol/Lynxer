# Rust Lynxer port — TODO

`rust-lynxer/` is a from-scratch Rust implementation of the Lynxer
interpreter. It is a **strict** port: syntax it does not implement fails with
an explicit `the Rust port does not implement ... yet` error instead of running
with different semantics. Everything below is the remaining work.

```bash
cd rust-lynxer
cargo build --release          # target/release/lynxer-rust
cargo test                     # unit tests + end-to-end tests
cargo run -- ../lynxer/examples/hello.lynx
cargo run -- --tokens <file>   # port tooling: token stream
cargo run -- --ast <file>      # port tooling: syntax tree
```

## Architecture

| Layer | Code | Notes |
| --- | --- | --- |
| Lexer | `lynxer/rust/lexer` (path dependency) | Already a fixture-parity port of `lexer.cpp`; reused unchanged |
| Messages/config | `lynxer/rust/config` (path dependency) | Same `lynxer.config` source as the C++ shell |
| AST + parser | `src/ast.rs`, `src/parser.rs` | Recursive descent mirroring `parser.cpp` precedence |
| Values + operators | `src/value.rs`, `src/ops.rs`, `src/types.rs` | `applyBinary`, `applyUnary`, `convertForType`, `to_chars` float formatting |
| Interpreter | `src/interp.rs` | Frame stack with the C++ environment's dynamic lookup |
| Diagnostics | `src/error.rs` | Same message → code mapping, `LE###` table read from `lynxer/errorcodes.txt`, `help:` tips |
| CLI | `src/main.rs` | Subset of the C++ shell |

Parity already checked by hand against `lynxer/lynxer` (stdout, stderr and exit
status identical): `examples/hello.lynx`, `examples/conditions.lynx`,
`examples/comments.lynx`, plus the arithmetic/loop/function/type-error programs
covered in `tests/cli.rs`.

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
- Builtins: `print`, `println`, `printf`/`printlnf`, `input`, `inputln`,
  `strOf`, `intOf`, `floatOf`, `returnLength`, `assert`, `overrideMain`,
  `raise`, `exceptionInfo`, `exceptionCode`.
- Diagnostics: `LE###` codes, source snippet with caret, `help:` tips, parser
  warnings, the exact C++ error text for the implemented checks.

## 1. Front end

- [x] Lexer reuse (`lynxer_lexer`) and error translation
- [x] Expression precedence chain, keyword operators, `not is`
- [x] Statement parser: declarations, assignment, conditionals, all loop forms
- [x] Function declarations, defaults, return annotations, duplicate checks
- [x] String interpolation: `inter"..."` and `printf`/`printlnf` format strings
- [ ] Nested `fn` declarations, `lambda`, `async`, function values/closures,
      codeblock parameters and inline codeblock arguments
- [x] `switch`/`case`/`default` (literal matching, bindings, list/tuple
      destructuring; enum destructuring still depends on enums)
- [x] `try`/`catch`/`finally`, `raise`, `exceptionInfo()`, `exceptionCode()`
- [ ] Templates (`template`/`build ... named`/`extending`), deprecated
      `class`/`init`/`new`/`extends`/`super`
- [ ] Structs, vargroups (declarations and `{...}` literals), enums
- [ ] `export` declarations and the C ABI signature checker
- [ ] Macros (`macro`, `pub`, token/codeblock parameters, imports)
- [ ] `shared` variables and the ownership/borrowing family
      (`varTransfer`, `varBorrow`, `unborrow`, ...)
- [ ] `import`, `importAs`, `importAll` (see phase 8)
- [ ] `global.` / `local.` prefixes and their deprecation warnings
- [ ] Deprecated-syntax warnings (`==`, `!=`, `&&`, `||`, bitwise symbols,
      `not is`); today they parse silently
- [ ] `forever()`-without-`break` warning and `suppressForeverWarning()`
- [ ] Typed receiver/method syntax (`value.method(...)`, field reads/writes)

## 2. Values and runtime

- [ ] `UInt64` values above `i64::MAX` (the C++ build carries them exactly;
      the port rejects such literals as out of range)
- [ ] `bytes`, `sentinel`, `object`, records, enums, codeblocks as `Value`
      variants; `fieldAccessOnNone` / `fieldUnknown` paths
- [ ] Integer overflow parity: C++ relies on wrapping here, so the port uses
      wrapping arithmetic; confirm each operation against `ops.cpp`
- [ ] Deep-copy/value semantics for the remaining container operations
- [ ] `typeNameOf`, generic type parameters (`type T of value`), named-type
      conversion rules
- [ ] Exception mapping: `catch (LE001)` / `catch (name)` support

## 3. Builtins (port the rest of `builtins.cpp`, ~7000 lines)

Already done: print family, console input, conversions, `returnLength`,
`assert`, `overrideMain`.

- [ ] String/text: `charAt`, `charCodeAt`, `substring`, `contains`, `find`,
      `split`, `replace`, `join`, `trim`, case conversion, formatting
- [ ] Lists/tuples: `listPush`, `listPop`, `listGet`, `listSet`, `listSlice`,
      `listJoin`, `listFind`, `listRemove`, `sortList`, `reverseList`,
      `listExtend`, `listInsert`, `listClear`, `range`, `seqFromTo`,
      `listRepeat`, `tupleCreate`, `tupleToList`, `listToTuple`
- [ ] Numeric: `intOf`/`floatOf` edge cases (`strtod` prefixes, hex, overflow),
      `abs`, `min`/`max`, `round`/`floor`/`ceil`, random helpers
- [ ] Type predicates: `isInt`, `isFloat`, `isStr`, `isList`, ... and
      `typeOf`/`typeNameOf`
- [ ] Object/vargroup/record builtins (`object`, `objectSet`, `objectGet`, ...)
- [ ] Ownership builtins (names-first argument dispatch)
- [ ] Native memory: `memoryAllocate`, `memoryRead*`, `memoryWrite*`,
      typed blocks/arrays/views, bounds/freed-address errors
- [ ] File handles: `filesystemOpen/Read/Write/Seek/Close`, directory helpers
- [ ] Process: `processStart/Read/Write/Wait/Kill`, pipes, environment
- [ ] Networking: managed sockets, TLS, DNS
- [ ] Async: `asyncRun`, `await`, `asyncGather`, cooperative thread yield
- [ ] `exit`/`sysExit`, interrupts, signal handling
- [ ] Native FFI: `nativeModule*`, `ffi*`, `nativeThread*` (see phase 9)

## 4. Modules and the standard library

- [ ] Source module loading: search order, `lynxer.config` `entry`, module
      namespaces, `pub` visibility, relative imports, import cycles/collisions
- [ ] `--list-stdlibs` including the `////` docstring blocks
- [ ] Native module loading through the frozen `lynxer_module_init_v1` ABI:
      the Rust interpreter can `dlopen`/`LoadLibrary` the same
      `lynxer/stdlib/*.so` files as the C++ build, which would cover all 43
      native backends without porting them
- [ ] Signature marshalling (`cdecl:<ret>(<args>)`), handle lifetimes,
      native callbacks into Lynxer, deferred errors across native frames
- [ ] Pure-Lynxer modules (`colorlib`, `shell`, `typing`, ...)
- [ ] Native-module ABI conformance tests against `lynxer/rust/abi` and the
      MSVC export check

## 5. Interpreter embedding and exports

- [ ] `lynxer.h` embedding API: `lynxer_ffi_call`, value conversion, host
      callbacks, thread safety/interpreter lock
- [ ] `--emit-library`, `--runtime`, `--cc` and the export DFN/signature rules
- [ ] `export` declarations wired to the embedding ABI

## 6. CLI parity (`src/main.rs` vs `shell.cpp`)

- [ ] `--lint`, `--format`, `--format-oneline`, `--validate-executeable`
- [ ] `--compile` / bundled executables / `--include` assets
- [ ] `--run-project`, `--init`, `--install`/`--uninstall`, project config
- [ ] Language server mode, debugger (`--debug`), REPL if present
- [ ] `--no-opt`, optimizer report (`LYNXER_OPT_REPORT`)
- [ ] Bytecode flag rejection parity (`--compile` replaced bytecode)
- [ ] Every usage/status/error message through `lynxer.config`
- [ ] Exit-code parity (including `exit` requests and interrupts)

## 7. Tools and diagnostics

- [ ] Linter (`lint.cpp`): unused variables/parameters, unreachable code,
      type mismatch hints, conversion warnings
- [ ] Formatter (`formatter.cpp`): canonical layout, idempotence, one-line mode
- [ ] Optimizer: integrate `lynxer/rust/optimizer` (it only folds literals
      today); the full pass must stay semantically neutral
- [ ] Debugger: breakpoints, step, frames, locals
- [ ] LSP: diagnostics, completion, hover, definition, references
- [ ] Error-code resolution pages/docs generation
- [ ] `errorcodes.h`-style generated mapping is already read at compile time
      from `lynxer/errorcodes.txt`; keep that as the single source

## 8. Platforms and packaging

- [ ] Windows: path separator, `SearchPath`, console/UTF-8 handling, DLL
      runtime collection, installer payload, MSVC native-module checks
- [ ] Linux arm64: build and run the ARM64 fixtures on an arm64 host
- [ ] Cross-build support and baseline ISA flags
- [ ] Package the binary with the C++ release pipeline (Arch, Inno Setup,
      Homebrew/Scoop manifests) or replace the C++ binary entirely
- [ ] Root `Makefile` targets: `buildRustLynxer`, `testRustLynxer`, and a
      parity target
- [ ] CI job building/testing `rust-lynxer` on Linux and Windows (currently
      only the C++ build is wired into `.github/workflows/lynxer-ci.yml`)

## 9. Parity harness

- [ ] Run every `lynxer/examples/*.lynx` through both interpreters and diff
      stdout/stderr/exit status; keep a checked-in allowlist of fixtures that
      are expected to differ while features land
- [ ] Add the port to `make testLynxer` as an optional stage
      (`LYNXER_RUST=1`) so both implementations are exercised by default
- [ ] Fuzz the parser with truncated/garbage input; both must reject with
      a source-located error, never panic
- [ ] Benchmark interpreter startup and loops against the C++ build
      (see `docs/benchmarks.md`)

## Known divergences

These are deliberate until the corresponding item lands; none of them silently
change the meaning of a program the port accepts.

- `exceptionInfo()` always names the program `<program>`; module-attributed
  errors will carry their source once module imports land.
- Integer literals above `i64::MAX` are rejected (no `UInt64` value yet).
- Dotted calls parse as direct calls (no module namespace values yet), so an
  unimported `math.abs(...)` reports `unknown function 'math.abs'` rather than
  a missing-module error.
- Deprecated operator spellings do not yet print their runtime warning.
- `forever()` without `break` does not yet print its warning.
- Native modules, ownership, records, enums, async and the embedding API are
  not implemented and say so explicitly.
- The library API (`execute_source`) always uses process stdin/stdout; an
  output sink for embedding/tests is part of the embedding work.
