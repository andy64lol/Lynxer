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
| Native calls | `lynxer/rust/ffi` (path dependency) | `libffi`-backed `lynxer_ffi_call`; also built as an `rlib` so the port can call it directly |
| Modules | `src/module.rs`, `src/native.rs` | Source path resolution and `lynxer_module_init_v1` loading of the same `stdlib/*.so` files |
| Builtins | `src/builtins.rs` | String/list/tuple/numeric builtins with C++ error text |
| AST + parser | `src/ast.rs`, `src/parser.rs` | Recursive descent mirroring `parser.cpp` precedence |
| Values + operators | `src/value.rs`, `src/ops.rs`, `src/types.rs` | `applyBinary`, `applyUnary`, `convertForType`, `to_chars` float formatting |
| Interpreter | `src/interp.rs` | Frame stack with the C++ environment's dynamic lookup |
| Diagnostics | `src/error.rs` | Same message → code mapping, `LE###` table read from `lynxer/errorcodes.txt`, `help:` tips |
| CLI | `src/main.rs` | Subset of the C++ shell |

Parity is enforced by `parity.py`: 58 of the 104 `.expected` fixtures are
byte-identical (stdout, stderr and exit status) against `lynxer/lynxer`; the
remaining 46 are listed in `allowlist.json`. A fixture that starts passing is
reported so its entry can be removed, and an unlisted failure fails the
harness. Run `make checkRustLynxer` to build both interpreters and run it.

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
- Builtins: print/input/conversion family, `assert`, `overrideMain`,
  `raise`/`exceptionInfo`/`exceptionCode`, plus string (`charAt`, `charCode`,
  `charOf`, `substring`, `trim`, `upper`, `lower`, `replace`, `splitStr`),
  list/tuple (`listPush`, `listGet`, `listSet`, `listSlice`, `listJoin`,
  `sortList`, `range`, `seqFromTo`, `tuple*`, ...), byte-buffer conversions,
  numeric and type builtins (`returnType`, `typeNameOf`, `sizeOf`, `sumOf`,
  `listAvg`, `sleep`, ...).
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
  checks; emitting an embedding library remains unfinished.
- Diagnostics: `LE###` codes, source snippet with caret, `help:` tips, parser
  warnings, the exact C++ error text for the implemented checks.

## 1. Front end

- [x] Lexer reuse (`lynxer_lexer`) and error translation
- [x] Expression precedence chain, keyword operators, `not is`
- [x] Statement parser: declarations, assignment, conditionals, all loop forms
- [x] Function declarations, defaults, return annotations, duplicate checks
- [x] String interpolation: `inter"..."` and `printf`/`printlnf` format strings
- [x] Nested `fn` declarations (qualified names and capture via caller frames)
- [x] Function values and closures (including named nested `lambda`)
- [x] Nested `async` declarations, `await` syntax, function codeblock
      parameters, and inline/named codeblock arguments (`asyncRun` task handles
      remain in the async builtins work)
- [x] `switch`/`case`/`default` (literal matching, bindings, list/tuple
      destructuring; enum destructuring still depends on enums)
- [x] `try`/`catch`/`finally`, `raise`, `exceptionInfo()`, `exceptionCode()`
- [x] Templates (`template`/`build`/`extending`) and deprecated classes
      (`class`/`init`/`new`/`extends`/`super`)
- [x] Template and class inheritance (`extending`/`extends`/`super`)
- [x] Structs (declarations, positional construction, field reads/writes)
- [x] Enums (typed variants, payload access, and switch patterns)
- [x] Vargroups (typed declarations/literals, nested fields, typed assignment)
- [x] `export` declarations and the C ABI signature checker
- [x] Importing `pub macro` definitions from source modules (local variadic
      token macros and codeblock parameters are supported)
- [x] `shared` variable declarations with mutable aliases
- [x] Ownership/borrowing builtins (`varTransfer`, `varBorrow`,
      `varBorrowMutate`, `varSwapAll`, `varSwapVal`, `varEndBorrow`, `unshare`,
      `borrowing`, and `beingBorrowed`)
- [x] `import`, `importAs`, `importAll` (source modules, aliases, wildcard
      imports with conflict checks)
- [x] `global.` / `local.` function prefixes (`global.` deprecation warning)
- [x] Deprecated-operator warnings (`==`, `!=`, `&&`, `||`, bitwise symbols,
      `not is`, `!!`, `~`) and setup-time suppression
- [x] `forever()`-without-`break` warning and `suppressForeverWarning()`
- [x] Typed field reads/writes for structs and vargroups
- [x] Typed receiver methods (`value.method(...)`) on templates and classes

## 2. Values and runtime

- [x] `UInt64` values above `i64::MAX`, preserving the full unsigned range
- [x] `bytes`, `sentinel`, and `object` values and their scalar/value semantics;
      `fieldAccessOnNone` / `fieldUnknown` diagnostic codes
- [x] Integer overflow parity for wrapping arithmetic, remainder, shifts,
      exponentiation, and the `i64::MIN / -1` floor-division edge
- [x] Deep-copy/value semantics for list, tuple, enum, byte-buffer, sentinel,
      and object values
- [x] `typeNameOf`, generic type parameters (`type T of value`), and named-type
      conversions
- [x] Exception mapping: `catch (LE###)` and `catch (name)` selectors

## 3. Builtins (port the rest of `builtins.cpp`, ~7000 lines)

Already done: print family, console input, conversions (including `strtod`-
style decimal/hex prefix parsing), `returnLength`, `assert`, `overrideMain`,
and the ownership/borrowing family. Core JSON/list/tuple work now includes
`listJsonArray`, `listJsonObject`, `listZip`, tuple sorting/mean/flatten/JSON
and slicing, tuple zip, and string-based list/tuple membership semantics.
Native-memory type size/alignment queries (`memoryTypeSize`,
`memoryTypeAlignment`, and `nativeTypeAlignment`) and struct layout queries
(`memoryStructSize`/`nativeStructSize`, alignments, field counts, offsets,
sizes, and types) are also implemented. Managed allocation/free/reallocation,
set/copy, typed reads/writes, and explicit-endian access are implemented and
pass the low-level memory fixture. Typed memory blocks, arrays, and views also
support allocation, viewing, indexed get/set, and length queries. Managed
filesystem open/read/write/close, metadata/listing, directory creation/removal,
rename/link, readlink, and chmod now pass the filesystem fixture. Serialized
atomic load/store/add and typed volatile access are supported. All four
`memoryProtect` modes are enforced at managed-access ranges without changing
host page permissions. `bytes` values support concatenation in addition to the
conversion and indexing builtins. Native mutex, condition, and semaphore
handles are also implemented.

- [x] String/text: `charAt`, `charCode`, `charOf`, `substring`, `trim`,
      `upper`/`lower`, `replace`, `splitStr`, and interpolation/formatting
- [x] Lists/tuples: `listPush`/`listPop`, `listGet`/`listSet`/`listSlice`,
      `listJoin`/`listIndex`/`listRemove`, `sortList`, `reverseList`,
      `listExtend`/`listInsert`/`listClear`, `range`, `seqFromTo`,
      `listRepeat`, `listZip`, tuple creation/conversions and collection
      operations, JSON conversion, sorting, flattening, and zip
- [ ] Numeric: `abs`, `min`/`max`, `round`/`floor`/`ceil`, random helpers
- [ ] Type predicates: `isInt`, `isFloat`, `isStr`, `isList`, ... and
      `typeOf`/`typeNameOf`
- [ ] Object/vargroup/record builtins (`object`, `objectSet`, `objectGet`, ...)
- [x] Managed native memory: `memoryAllocate`, `memoryAllocateZeroed`,
      `memoryReallocate`, `memoryFree`, `memorySet`, `memoryCopy`, typed
      `memoryRead*`/`memoryWrite*`, and explicit-endian access with bounds and
      freed-address diagnostics (each Vec-backed allocation is capped at
      256 MiB and uses an opaque handle rather than a host pointer)
- [x] Typed memory blocks/arrays/views: allocation, views, indexed get/set,
      length queries, and bounds validation
- [x] Native structs: allocation and typed field get/set
- [x] Native allocation handles: `nativeHandleAllocate`, `nativeHandleAddress`,
      `nativeHandleIsAlive`, `nativeHandleFree`, and validated address-value
      access
- [x] Atomic and volatile memory builtins: supported integer atomic widths,
      wrapping fetch-add, typed volatile reads/writes, and range-based
      `read`/`readwrite`/`execute`/`none` protection enforcement (`execute`
      cannot make managed memory executable)
- [x] Native mutex, condition, and semaphore builtins: ownership checks,
      non-blocking paths, close validation, and waiting/wakeup support
- [ ] Host-pointer/native-call interop and real OS page protection
- [x] Managed filesystem: open/read/write/close, stat/list, mkdir/remove,
      rename/link/readlink, and chmod (no seek builtin exists in C++)
- [ ] Process: `processStart/Read/Write/Wait/Kill`, pipes, environment
- [ ] Networking: managed sockets, TLS, DNS
- [ ] Async: `asyncSleep` and `nativeThreadYield` (blocking fallbacks);
      `asyncRun`, `await`, `asyncGather`, and cooperative thread yield
- [ ] `exit`/`sysExit`, interrupts, signal handling
- [ ] Native FFI and thread management: `nativeModule*`, `ffi*`,
      `nativeThreadStart`/join/status/detach (see phase 9)

## 4. Modules and the standard library

- [ ] Source module loading: search order, `lynxer.config` `entry`, module
      namespaces, `pub` visibility, relative imports, import cycles/collisions
- [ ] `--list-stdlibs` including the `////` docstring blocks
- [x] Native module loading through the frozen `lynxer_module_init_v1` ABI:
      the Rust interpreter loads the same `lynxer/stdlib/*.so` files as the C++
      build and calls them through `lynxer_ffi_call`
- [ ] Host callback API (`lynxer_module_attach_v1`/`v2`): some stdlib functions
      (e.g. `numutils.cleanFloat`) call back into Lynxer, which needs `invoke`,
      `program_args`, `blocking`, `interrupted` and `request_exit` callbacks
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
- [x] Root `Makefile` targets: `buildRustLynxer`, `testRustLynxer`,
      `checkRustLynxer`, `lintRustLynxer`, `cleanRustLynxer`
- [x] CI steps building/testing `rust-lynxer` and running the parity harness on
      Linux, and building/testing it on Windows

## 9. Parity harness

- [x] Run every `lynxer/examples/*.lynx` through both interpreters and diff
      stdout/stderr/exit status via `rust-lynxer/parity.py`, with a checked-in
      `allowlist.json` for known divergences
- [x] Add the port to `make testLynxer` as an optional stage
      (`LYNXER_RUST=1`) so both implementations can be exercised together
- [ ] Fuzz the parser with truncated/garbage input; both must reject with
      a source-located error, never panic
- [ ] Benchmark interpreter startup and loops against the C++ build
      (see `docs/benchmarks.md`)

## Known divergences

These are deliberate until the corresponding item lands; none of them silently
change the meaning of a program the port accepts. The current fixture-level
list is `allowlist.json` (53 entries). The broad categories are:

- Native host callbacks are not wired, so stdlib functions that call back into
  Lynxer (e.g. `numutils.cleanFloat`) report `unknown function`.
- Builtins backed by C++ runtime state are missing: `memory*`, `ffi*`,
  `nativeThread*`, `nativeMutex*`, `processSpawn`,
  `networkingOpen`, `filesystemOpen`, `soundLoad`, `routeGet`, ...
- Async runtime builtins such as `asyncRun` and task handles are not yet
  implemented; async declarations and `await` syntax are supported.
- `exceptionInfo()` always names the program `<program>`; module-attributed
  errors will carry their source once diagnostics are attributed.
- `program_args` differs: the port sees argv including the interpreter path,
  while the C++ build strips it.
- The library API (`execute_source`) always uses process stdin/stdout; an
  output sink for embedding/tests is part of the embedding work.
