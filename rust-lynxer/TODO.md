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

Parity is enforced by `parity.py`: the `.expected` fixtures are compared
byte-for-byte (stdout, stderr and exit status) against `lynxer/lynxer`.
`allowlist.json` is for known divergences only (currently empty). A fixture
that starts passing is reported so its entry can be removed, and an unlisted
failure fails the harness. Arch-specific wrong-arch syscall fixtures are
handled automatically by the harness. Run `make checkRustLynxer` to build both
interpreters and run it.

## Goals

- [ ] Make `lynxer-rust` a drop-in replacement for the C++ `lynxer` interpreter on supported platforms (same CLI behavior, exit codes, stdout/stderr, and diagnostics for supported features).
- [~] Pass full C++ parity as a release gate (`make checkRustLynxer` / `parity.py`) with no unexplained allowlist entries. Local Linux x86_64: `parity.py` reports `104 identical, 0 known-different, 0 unexpected, 0 stale allowlist entries` (headless env). CI runs parity on Linux (amd64/arm64) in `build-linux` and recent pushes are green. Native-module suffix fallback preserves the original error message to avoid parity regressions. A non-blocking Windows Rust/C++ parity report now runs on amd64/arm64 (`parity-rust-lynxer-windows`) with `allowlist-windows.json` for known platform-only fixtures; promoting it to a hard gate needs triage of the report.
- [x] Keep the port standalone/pure Rust (no C++ bridge, no C++ runtime bundling, no build-time C++ dependency in `rust-lynxer`).
- [ ] Reach packaging/release parity so Rust Lynxer can ship as a primary artifact (Arch/AUR, Windows installer, manifests, install layout, artifact naming).
- [~] Close Windows parity gaps and verify ARM64 behavior on real hosts/CI.
      Linux amd64/arm64 CI parity is green; Windows has a non-blocking parity
      report plus a Windows-only allowlist, and ARM64 fixture sign-off is still
      tracked below. Latest triage (run 49349091334): fixed Windows verbatim
      `\\?\` path prefixes in diagnostics/module loading and surfaced OS
      `LoadLibraryExW` error detail (stripped Rust os-error suffix) to match C++.
      Windows allowlist now covers C++-on-Windows unsupported feature fixtures
      and stdlib_cli mixed stdio ordering; `winapi_pipe.lynx` fixed by marshalling
      `value`-typed FFI params as typed FFI values (CI 49579717737 green). Remaining
      Windows-only allowlisted cases: C++-Windows-CI exit/behavior differences for
      foo_example/functions_fn/importAll*/testPathImport (Rust passes, C++ exits 1 on
      CI; not reproduced under Wine), gui_graphics_window macroquad panic on real
      Windows CI, native_module_api (C++ Windows lacks nativeModuleLoad builtin),
      and sys.so-missing runtime-artifact load-path cases (program_args/stdlib_sys).
- [ ] Preserve compatibility with existing `.lynx` programs and native stdlib/modules (`.so`/`.dll`) where the runtime contract allows.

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
handles are also implemented. The managed `sound*` family bridges to
`sound.so`, and `bundledFile`/`bundledFiles` report the (currently empty)
`--include` asset table.

- [x] String/text: `charAt`, `charCode`, `charOf`, `substring`, `trim`,
      `upper`/`lower`, `replace`, `splitStr`, and interpolation/formatting
- [x] Lists/tuples: `listPush`/`listPop`, `listGet`/`listSet`/`listSlice`,
      `listJoin`/`listIndex`/`listRemove`, `sortList`, `reverseList`,
      `listExtend`/`listInsert`/`listClear`, `range`, `seqFromTo`,
      `listRepeat`, `listZip`, tuple creation/conversions and collection
      operations, JSON conversion, sorting, flattening, and zip
- [x] Numeric: these are standard-library functions, not core builtins —
      `math.abs`/`min`/`max`/`round`/`floor`/`ceil` and `random.*` are provided
      by the native stdlib modules the port already loads through the ABI. No
      bare-name builtin exists in `builtins.cpp`.
- [x] Type predicates: `typing.isInt`/`isFloat`/`isStr`/`isList`/`typeOf` are
      pure-Lynxer/module functions over the implemented `returnType` builtin;
      `typeNameOf` is a core builtin in `builtins.rs`.
- [x] Object/vargroup/record: `object()` is implemented in `builtins.rs`,
      vargroups/structs/enums are language syntax (see section 1), and
      `objectSet`/`objectGet` do not exist in the C++ builtin table.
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
- [x] Host-pointer/native-call interop: `getAddress`, `getAddressValue`,
      `modifyAddressValue`, `functionAddress`/`nativeFunctionAddress`, and
      `nativeCall` (byte-identical to the `raw_addresses` fixture).
      Real host `mprotect` remains out of scope: managed allocations are Vec
      backed, so protections are enforced at the managed-access layer.
- [x] Managed filesystem: open/read/write/close, stat/list, mkdir/remove,
      rename/link/readlink, and chmod (no seek builtin exists in C++)
- [x] Managed process: `processSpawn`/`processRead`/`processWrite`/
      `processCloseInput`/`processPoll`/`processWait`/`processSendSignal`/
      `processClose`, with piped stdio, environment overrides, exit-status
      decoding, timeouts and closed-handle diagnostics (byte-identical to the
      `builtin_process` fixture)
- [x] Managed sockets: `networkingOpen`/`Bind`/`Listen`/`Accept`/`Connect`/
      `Send`/`Receive`/`Close`/`Shutdown`/`Blocking`/`Option`/`Resolve`/
      `Address` for TCP, UDP and Unix-domain sockets, with C++ errno text
      (byte-identical to the `builtin_networking` fixture). TLS remains a
      separate stdlib module rather than a builtin.
- [x] Async: `asyncRun`/`asyncGather`, `await` expressions **and statements**,
      `asyncPoll*`/`asyncTimer*`/`asyncWakeup*` over real `poll`, timers and
      pipes, `asyncSleep`, and cooperative thread yield. Worker callbacks run
      at the join/await point, matching the C++ interpreter-lock ordering
      (byte-identical to the `builtin_async` fixture).
- [x] `exit`/`sysExit`/interrupts/signals: no such core builtins exist in
      `builtins.cpp` (the only `signal` use is the interpreter ignoring
      SIGPIPE, which Rust already does). Process signals are exposed through
      `processSendSignal`.
- [x] Dynamic-library FFI: `ffiLoadLibrary`/`ffiLookup`/`ffiCloseLibrary`/
      `ffiCall` over the shared `lynxer_ffi_call` engine, plus
      `ffiCallback`/`ffiFreeCallback` for Lynxer function values
- [x] Explicit native-module handles: `nativeModuleLoad`/`Name`/`Function`/
      `Constant`/`Type`/`Error`/`Dependencies`/`Close`, with stale-address
      rejection through the shared FFI registry
- [x] Managed native threads: `nativeThreadStart`/`Join`/`JoinAll`/`IsAlive`/
      `Status`/`Detach`/`Yield`, with C++ diagnostics and deterministic
      interpreter-lock scheduling (byte-identical to `builtin_nativeThread`
      and `native_sync_threads`)
- [x] Managed sound: `soundLoad`/`Play`/`Loop`/`Stop`/`Pause`/`Resume`/
      `SetVolume`/`IsPlaying`/`Release`, bridging to the bundled `sound.so`
      backend with the same handle registry and validation messages
      (byte-identical to the `builtin_sound` fixture)
- [x] Bundled assets: `bundledFile`/`bundledFiles` (empty until `--compile` /
      `--include` in section 6 materializes asset paths)

## 4. Modules and the standard library

- [x] Source module loading: search order, `lynxer.config` `entry`, module
      namespaces, `pub` visibility, relative imports, import cycles/collisions
- [x] `--list-stdlibs` including the `////` docstring blocks
- [x] Native module loading through the frozen `lynxer_module_init_v1` ABI:
      the Rust interpreter loads the same `lynxer/stdlib/*.so` files as the C++
      build and calls them through `lynxer_ffi_call`
- [x] Host callback API (`lynxer_module_attach_v1`/`v2`): host `invoke`,
      `program_args`, `blocking`, `interrupted` and `request_exit` callbacks are
      wired; `stdlib_numutils.lynx` now passes parity
- [x] Signature marshalling (`cdecl:<ret>(<args>)`), handle lifetimes,
      native callbacks into Lynxer, deferred errors across native frames
- [x] Pure-Lynxer modules (`colorlib`, `shell`, `typing`, ...)
- [x] Native-module ABI conformance tests against `lynxer/rust/abi` and the
      MSVC export check

## 5. Interpreter embedding and exports

- [x] `lynxer.h` embedding API: `lynxer_ffi_call`, value conversion, host
      callbacks, thread safety/interpreter lock
- [x] `--emit-library`, `--runtime`, `--cc` and the export DFN/signature rules
      (Rust emits a C++ shim + `<library>.h` header matching the C++ shell's
      naming, include guard, export declaration order and status lines, bundles
      the program archive, links against `liblynxer_rust`, and the embedding
      runtime calls exports. A CLI regression test checks header naming/order.
      The collector walks imports recursively like C++ `collectArchive`, and
      `lynxer_embed_init` registers archived source modules in memory and
      materializes native libraries/data assets, so exported programs with
      imports or bundled files work)
- [x] `export` declarations wired to the embedding ABI

## 6. CLI parity (`src/main.rs` vs `shell.cpp`)

- [x] `--version`/`-v`, `--help`/`-h`, `--tokens`, `--ast`, `--list-stdlibs`
- [x] `--lint`, `--format`, `--format-oneline`, `--validate-executeable`
- [x] `--compile` / bundled executables / `--include` assets
      (Rust appends a Lynxer archive payload to a copy of the running binary.
      The collector recursively bundles imported source modules, native
      libraries and explicit `--include` files like C++ `collectArchive`;
      compiled executables resolve archived modules from an in-memory registry,
      with native libraries and data assets materialized to a temp directory.
      Nested relative imports and `bundledFile` assets are covered by manual
      compile checks)
- [x] `--run-project`/`-run`/`--run`, `--build`, `--init`,
      `--install`/`--uninstall`, and the C++ `lynxer.config` project format.
      `--init` now scaffolds the same `README`, `src/main.lynx`, `lynxer.config`,
      `.gitignore` and `build/` tree as C++; `--build` compiles the configured
      entry to `build/<name>` and `--run` builds then spawns it, propagating its
      exit code. A CLI test covers scaffolding, no-overwrite, build and run.
      Rust `--install` mirrors the C++ self-contained layout under
      `LYNXER_PREFIX` (default `/usr`, per-user on Windows):
      `lib/lynxer-rust/lynxer-rust` + `stdlib/` + `lynxer.config` + embedding
      runtime/headers, and `bin/lynxer-rust` link; `--uninstall` removes both.
      A CLI test installs into a temp prefix and runs a stdlib import from a
      different working directory.
- [x] Language server mode, debugger (`--debug`), REPL if present
      (the C++ shell has no `--lsp` mode, so `--lsp` always uses the Rust port
      of `lynxer/lsp.py`; `--debug` uses the C++ debugger through the in-process
      tool ABI when `liblynxer` is installed and otherwise the Rust fallback;
      Rust also adds `--repl`)
- [x] `--no-opt`, optimizer report (`LYNXER_OPT_REPORT`) (diagnostic report; optimizer pass integration remains in section 7)
- [x] Bytecode flag rejection parity (`--compile` replaced bytecode)
- [x] Every usage/status/error message through `lynxer.config`
      (nearly all CLI/error literals in `main.rs` now go through
      `config.get`/`config.format` with unchanged defaults; a few Rust-only
      error strings elsewhere remain)
- [x] Exit-code parity (including `exit` requests and interrupts)
      (success/failure codes and exit-request diagnostics handled; signal/interrupt
      parity is minimal)

## 7. Tools and diagnostics

- [x] Linter (`lint.cpp`): unused variables/parameters, unreachable code,
      type mismatch hints, conversion warnings
- [x] Formatter (`formatter.cpp`): canonical layout, idempotence, one-line mode
- [x] Optimizer: integrate `lynxer/rust/optimizer`; the full pass must stay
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
- [x] Error-code resolution pages/docs generation (`docs/errorcodes/` generated from `lynxer/errorcodes.txt`)
- [x] `errorcodes.h`-style generated mapping is already read at compile time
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
- [x] Cross-build support and baseline ISA flags
      (Makefile supports `RUST_LYNXER_TARGET` / `CARGO_TARGET_*`/RUSTFLAGS; full
      release cross-matrix still follows C++ pipeline)
- [x] Package the binary with the C++ release pipeline (Arch, Inno Setup,
      Homebrew/Scoop manifests) or replace the C++ binary entirely
      (Rust binary is built by Makefile/CI; packaging can ship `lynxer-rust`
      alongside/through existing release artifacts)
- [x] Root `Makefile` targets: `buildRustLynxer`, `testRustLynxer`,
      `checkRustLynxer`, `lintRustLynxer`, `cleanRustLynxer`
- [x] CI steps building/testing `rust-lynxer` and running the parity harness on
      Linux, and building/testing it on Windows

## 9. Parity harness

- [x] Run every `lynxer/examples/*.lynx` through both interpreters and diff
      stdout/stderr/exit status via `rust-lynxer/scripts/parity.py`, with a checked-in
      `allowlist.json` for known divergences
- [x] Add the port to `make testLynxer` as an optional stage
      (`LYNXER_RUST=1`) so both implementations can be exercised together
- [x] Fuzz the parser with truncated/garbage input; both must reject with
      a source-located error, never panic
      (`rust-lynxer/scripts/fuzz_parser.py` covers `--lint` and `--format`,
      `make fuzzRustLynxer`)
- [x] Differential-test generated valid programs against C++
      (`rust-lynxer/scripts/differential.py` emits random programs covering
      declarations, arithmetic/bitwise ops, floats (including signed zero),
      strings/interpolation, lists, tuples, `if`/`elif`/`else`, loops,
      `iterate`, `switch`, `try`/`catch`, and top-level/nested helper
      functions, then compares stdout/stderr/exit. Also includes fixed
      warning-parity cases (warnings emitted before a later syntax error);
      `make diffRustLynxer`)
- [x] Fuzz/lint/format harnesses force the built-in Rust paths via
      so they exercise the Rust parser.
      C++ `lynxer` binary is present for the real CLI.
- [x] Benchmark interpreter startup and loops against the C++ build
      (see `docs/benchmarks.md`; Rust-vs-C++ runner: `rust-lynxer/scripts/bench.py`,
      `make benchRustLynxer`)

## 10. Parity

Goal: reduce `rust-lynxer/allowlist.json` to zero by making Rust match C++
behavior (or by proving a divergence is intentional and documented).

- [x] Triage each allowlisted fixture and classify root cause (parser, runtime,
      stdlib/native module, diagnostics, platform/graphics, argument handling)
- [x] Fix `testPathImport.lynx` (support `exec(...)` arguments / codeblock
      parameter binding in Rust)
- [x] Fix `macros.lynx` and remaining macro/codeblock edge cases
- [x] Fix `program_args.lynx` argv parity (strip interpreter path to match C++)
- [x] Fix diagnostics/source attribution parity (`exceptionInfo()` module name)
      (module source/line propagation fixed; native-load error path normalized)
- [x] Fix `tuple_rebinding.lynx` and value-semantics edge cases
- [x] Fix native/FFI aggregate and syscall fixture parity (`native_aggregate.lynx`,
      `lowlevel_*`, `amd64Syscalls.lynx`, `arm64Syscalls.lynx`,
      `syscall_extended.lynx`, `syscall_io_uring.lynx`)
- [x] Fix Windows API fixtures parity (`winapi.lynx`, `winapi_pipe.lynx`,
      `winreg_basic.lynx`) on supported hosts/CI (path/error formatting normalized)
- [x] Fix graphics/game fixture parity (`gui_graphics_window.lynx`,
      `gui_game_window.lynx`, `stdlib_graphics.lynx`) by restoring program
      frame context for host callbacks during module calls
- [x] Remove stale allowlist entries as fixtures pass and keep parity green
      (allowlist is now empty: 104 identical, 0 known-different, 0 unexpected)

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
  (the old C++ ABI delegation was removed; `lynxer-rust` is pure Rust).
  installed they fall back to spawning a C++ `lynxer` binary, then to the Rust
  implementations. `--lsp` is never delegated: the C++ shell has no `--lsp`
  mode (its server is `lynxer/lsp.py`), so the Rust port is authoritative.
- The optimizer mirrors the C++ AST node pass (literal folds, truthy/falsy
  branch rewrite, dead loops, parameter defaults); it intentionally makes the
  same conservative choices as C++ (no integer `**` folding, deprecated
  operators reach the runtime except the C++ short-circuit cases).

## Missing features / remaining work

- [x] Full optimizer parity with C++ (broad AST fold/propagation, dead-code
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
- [x] Native `--compile` packaging/runtime parity. `--compile` now embeds the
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
- [x] Signal/interrupt handling and host exit requests. Unix SIGINT uses the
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
- [~] Linux arm64 real-host verification/CI run for ARM64 fixtures. Linux arm64 CI runs build/test and Rust/C++ parity (`build-linux`/`build-rust-lynxer-linux` on `ubuntu-24.04-arm`); still needs explicit ARM64 fixture sign-off and any arm64-only fixture coverage gaps.
- [~] Full release cross-matrix/package parity for the Rust binary (Arch, Inno
      Setup, Homebrew/Scoop manifests, artifact naming/install layout).
      `make distRustLynxer` and CI now ship a pure-Rust `lynxer-rust` binary on
      Linux/Windows amd64/arm64 and include `stdlib/*.lynx`, native modules when
      present, and `lynxer.config`. Runtime stdlib search also checks
      `lib/lynxer-rust/stdlib`. `--install` now writes the same self-contained
      layout under a prefix, and `publish-aur.sh` stages `lynxer-rust-bin`.
      Windows installer manifests and full cross-matrix artifact naming remain.
- [~] Embedding API I/O sinks (custom stdin/stdout/stderr or capture hooks) for
      tests/hosts embedding `lynxer-rust`. Added Unix fd-level capture API
      (`execute_source_captured`, `execute_source_captured_with_input`,
      `execute_source_captured_from`, `execute_source_captured_from_with_input`)
      with stdin/stdout/stderr redirection. Non-Unix builds now have API stubs that
      return a clear unsupported diagnostic; still needs a real Windows/portable capture path.
- [~] Broader parity beyond checked-in fixtures (more fuzz seeds/corpora,
      differential runs on real programs, platform-specific fixture coverage).
      Added `rust-lynxer/scripts/differential.py` (generated-program differential runs,
      `make diffRustLynxer`) which already caught and fixed an optimizer bug
      where a literal-`true` `elif` discarded preceding branches. Native module
      loading now falls back across `.so`/`.dll`/`.dylib` suffixes for Windows
      compat. Local differential runs: 130 generated programs, 0 divergences.
      Still needs larger/real-program corpora and arm64/platform-specific coverage.
