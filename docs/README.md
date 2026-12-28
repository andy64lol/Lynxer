# Lynxer documentation

Lynxer is a small, standalone C++ toolchain for the Lynxer language. It runs
`.lynx` programs without a Python runtime and ships its standard library as
native shared libraries. It provides standalone Linux and Windows executables,
43 natively backed modules, an AST optimizer, a frozen native-module ABI, a
source debugger, a language server and performance benchmarks. See
[limitations.md](limitations.md) for planned runtime and
standard-library improvements.

## Contents

**Getting started**

| Document | What it covers |
| --- | --- |
| [install.md](install.md) | Requirements, build commands, artifacts, environment variables |
| [CLI.md](CLI.md) | Every flag, exit code, and error behaviour of the `lynxer` executable |
| [errorlist.md](errorlist.md) | Lexer, parser, lint, runtime, CLI, and standard-library errors and warnings |
| [errors/index.md](errors/index.md) | Individual resolution guides for every stable `LE###` diagnostic |
| [language-server.md](language-server.md) | stdio LSP setup, diagnostics, completion, hover and navigation |
| [benchmarks.md](benchmarks.md) | Interpreter, optimizer and compiled startup measurements |

**The language**

| Document | What it covers |
| --- | --- |
| [language.md](language.md) | Program structure, variables, operators, control flow, functions, scoping, interpolation |
| [functions.md](functions.md) | `fn` declarations, nested and module-qualified calls, named `lambda`, inferred generic parameters, and caller-supplied codeblocks |
| [contracts-and-exists.md](contracts-and-exists.md) | Function `require`/`ensure` contracts and `exists` checks |
| [deprecated.md](deprecated.md) | Complete deprecated syntax and API migration reference |
| [macros.md](macros.md) | File-scoped macros, `pub` exports, token arguments and codeblock parameters |
| [operators.md](operators.md) | The operator set and precedence |
| [conditionals.md](conditionals.md) | `if`/`elif`/`else` and `switch`/`case`/`default` |
| [loops.md](loops.md) | `while`, `for` (C style and range), `doWhile`, `iterate`, `forever` |
| [try-catch.md](try-catch.md) | The `try`/`catch` statement, `raise`, and `exceptionInfo()` |
| [types.md](types.md) | Every type name, ranges, and conversion rules |
| [lists.md](lists.md) | `list` and `tuple` values and their builtins |
| [tuples.md](tuples.md) | Immutable ordered sequences |
| [codeblocks.md](codeblocks.md) | Inline codeblock arguments |
| [structs.md](structs.md) | Data-only records |
| [templates.md](templates.md) | Header constructors, `build ... named`, fields, methods, and `extending` inheritance |
| [classes.md](classes.md) | Deprecated class form: `init`, `new`, `extends`, `super` |
| [enums.md](enums.md) | Tagged unions and `switch` patterns |
| [vargroups.md](vargroups.md) | Records with defaulted fields |
| [modules.md](modules.md) | `import`, search order, module member access |
| [importAs.md](importAs.md) | Aliasing an imported module |

**Internals and reference**

| Document | What it covers |
| --- | --- |
| [builtins.md](builtins.md) | Every function the interpreter implements itself |
| [syscalls.md](syscalls.md) | Linux syscall overview and links to the OS/architecture references |
| [stdlib/linux-amd64.md](stdlib/linux-amd64.md) | The native-backed Linux amd64 syscall module |
| [stdlib/linux-arm64.md](stdlib/linux-arm64.md) | The native-backed Linux arm64 syscall module |
| [stdlib/winAPI-amd64.md](stdlib/winAPI-amd64.md) | The native-backed Windows amd64 API module |
| [stdlib/winAPI-arm64.md](stdlib/winAPI-arm64.md) | The native-backed Windows arm64 API module |
| [syscalls/linux-amd64.md](syscalls/linux-amd64.md) | Linux amd64 syscall details |
| [syscalls/linux-arm64.md](syscalls/linux-arm64.md) | Linux arm64 syscall details |
| [async.md](async.md) | Local `async` sub-functions, `await`, and the `async*` builtins |
| [native-memory.md](native-memory.md) | Typed raw memory, blocks/arrays/views, native struct layouts |
| [filesystem.md](filesystem.md) | The handle-based `filesystem*` API |
| [networking.md](networking.md) | The managed `networking*` socket API |
| [process.md](process.md) | The managed `process*` subprocess API |
| [native-module-abi.md](native-module-abi.md) | Writing a native `.so` module: entry point, signatures, data conventions |
| [native-modules.md](native-modules.md) | Using native modules, the `nativeModule*`/`ffi*` handle APIs |
| [embedding.md](embedding.md) | Exporting Lynxer functions to a C ABI other languages can call |
| [stdlib-contracts.md](stdlib-contracts.md) | The frozen contract every wrapper and backend must satisfy |
| [extending.md](extending.md) | Adding a stdlib module end to end |
| [stdlib/](stdlib/) | One page per standard-library module |
| [legacy-surface.md](legacy-surface.md) | The original feature surface and its replacements |
| [removed-features.md](removed-features.md) | Bytecode, Python bridging and other removed features |
| [limitations.md](limitations.md) | Deliberate constraints and what is not implemented |
| [windows.md](windows.md) | Windows build status, embedding, and the features excluded from it |
| [windows-api.md](windows-api.md) | The native-backed Win32 architecture modules |
| [winapi/windows-amd64.md](winapi/windows-amd64.md) | WinAPI behavior on Windows amd64 |
| [winapi/windows-arm64.md](winapi/windows-arm64.md) | WinAPI behavior on Windows arm64 |

## Build and run

```bash
make buildLynxer        # interpreter + every native stdlib module
lynxer/lynxer program.lynx
lynxer/lynxer --list-stdlibs
```

The root `Makefile` builds both implementations; `make` alone builds everything.
`make buildLynxer` builds the interpreter and the native modules, and
`make buildLynxerArm64` cross-builds the ARM64 interpreter.
`make testLynxer` runs the whole suite:

1. `lynxer/scripts/check_module_contracts.py` — wrapper/backend contract check.
2. Every `lynxer/examples/*.expected` fixture, diffed on stdout+stderr,
   including the optimizer and low-level native-memory/syscall fixtures.
3. Interpreted-versus-`--compile-legacy` bundler parity for a set of fixtures (and native `--compile` smoke tests).
4. The `--format`/`--format-oneline` formatter fixture (output, idempotence, and
   that the formatted file still runs) and the `--validate-executeable`
   self-check.
5. The bundled-executable, `--include`, and bytecode-removal checks.

The CI workflow (`.github/workflows/lynxer-ci.yml`) runs `make testLynxer` on
Linux and Windows. The display, sound and TLS fixtures are not skipped: the
graphics/game fixtures run headless, the sound backend uses a null output device
(`LYNXER_SOUND_NULL=1`), and the TLS fixture uses checked-in certificates.

A Rust toolchain is required: every Rust-backed module and the native-call
engine are built by `cargo`, and a missing toolchain or a failed build fails
`make` instead of dropping a backend. `python3` is required for the two check
scripts in the test suite.

## Standard library modules

There are 50 bundled modules. A module is exposed to Lynxer by
`stdlib/<name>.lynx` and backed by a `stdlib/<name>.so`. The backends marked
*Rust* come from the `lynxer_stdlib` package under `rust/` (`json` is its own
package in the same workspace); *pure* modules are written in Lynxer only and
need no shared library.

| Module | Backend | Implementation |
| --- | --- | --- |
| [collections](stdlib/collections.md) | Pure Lynx | - |
| [cli](stdlib/cli.md) | native | POSIX process/env/terminal APIs |
| [colorlib](stdlib/colorlib.md) | pure | ANSI escape sequences |
| [compress](stdlib/compress.md) | Rust | `flate2`/`zstd`/`brotli`/`lz4_flex`/`zip`/`tar` (`rust/compress`) |
| [crypto](stdlib/crypto.md) | Rust | `sha2`/`sha1`/`md-5`/`sha3`/`blake3`/`hmac`/`subtle`/`getrandom`/`ed25519-dalek` (`rust/crypto`) |
| [csv](stdlib/csv.md) | native | hand-written CSV/TSV reader and writer |
| [debug](stdlib/debug.md) | native + pure | `<chrono>`, `getrusage`, assertions in Lynxer |
| [encoding](stdlib/encoding.md) | Rust | `base64`, `hex`, `data-encoding`, `bs58`, `ascii85`, `percent-encoding`, `quoted_printable` (`rust/encoding`) |
| [fileIO](stdlib/fileIO.md) | native | `<fstream>`, `<filesystem>` |
| [game](stdlib/game.md) | Rust | `macroquad` (`rust/game`) |
| [graphics](stdlib/graphics.md) | Rust | `macroquad` (`rust/graphics`) |
| [gtk](stdlib/gtk.md) | C++/Rust | GTK3 (`gtk+-3.0`, pkg-config) |
| [qt](stdlib/qt.md) | C++/Rust | Qt5 Widgets (`Qt5Widgets`, pkg-config) |
| [slint](stdlib/slint.md) | C++ | Optional Slint runtime (`LYNXER_HAS_SLINT` for linked backend) |
| [image](stdlib/image.md) | Rust | `image` (`rust/image`) |
| [ini](stdlib/ini.md) | Rust | `rust-ini` (`rust/ini`) |
| [js](stdlib/js.md) | native | the `node` binary |
| [json](stdlib/json.md) | Rust | `serde_json` (`rust/json`) |
| [lua](stdlib/lua.md) | Rust | `mlua` with vendored Lua 5.4 (`rust/lua`) |
| [math](stdlib/math.md) | native | `<cmath>` plus statistics and vector helpers |
| [multiprocessing](stdlib/multiprocessing.md) | native + pure | `std::thread` and shell subprocesses |
| [network](stdlib/network.md) | Rust | `ureq` + `tungstenite` over `rustls` |
| [numutils](stdlib/numutils.md) | Rust | exact decimal (`rust_decimal`) and rational (`num-rational`) arithmetic (`rust/numutils`) |
| [os](stdlib/os.md) | native | `<filesystem>`, POSIX |
| [path](stdlib/path.md) | native | `<filesystem>`, POSIX `stat` |
| [random](stdlib/random.md) | native | seeded linear congruential generator in C++ |
| [raylib](stdlib/raylib.md) | Rust | `raylib` 6.0 via `raylib-sys` (`rust/raylib`) |
| [re](stdlib/re.md) | Rust | `fancy-regex` (`rust/re`) |
| [regex](stdlib/regex.md) | Rust | `fancy-regex` with a named-pattern cache (`rust/regex`) |
| [server](stdlib/server.md) | Rust | `axum` + `tokio` |
| [shell](stdlib/shell.md) | native | `popen`, `std::system` |
| [sound](stdlib/sound.md) | Rust | `rodio` + `cpal` + `symphonia` |
| [sqldb](stdlib/sqldb.md) | Rust | `rusqlite` (bundled SQLite) |
| [sys](stdlib/sys.md) | native | C++ runtime and POSIX |
| [text](stdlib/text.md) | Rust + Lynxer | Unicode operations and string helpers |
| [time](stdlib/time.md) | native | `<chrono>`, `<ctime>` |
| [toml](stdlib/toml.md) | Rust | `toml` (`rust/toml`) |
| [tui](stdlib/tui.md) | Rust | `ratatui` + `crossterm` |
| [typing](stdlib/typing.md) | pure | Lynxer type builtins |
| [uuid](stdlib/uuid.md) | Rust | `uuid` (`rust/uuid`) |
| [watch](stdlib/watch.md) | Rust | `inotify` (`rust/watch`) |
| [xml](stdlib/xml.md) | Rust | `quick-xml` (`rust/xml`) |
| [yaml](stdlib/yaml.md) | Rust | `serde_yml` (`rust/yaml`) |

The Rust workspace has five member packages. `lynxer_stdlib` (the workspace
root) owns the 27 module `cdylib` example targets other than `json`; one
`cargo build --examples` builds them all in parallel, and each backend keeps
its own crate root under `rust/<name>/src/`. `json` is a separate package
because it is the only backend that enables `serde_json`'s `preserve_order`
feature: Cargo unifies features across a package, and that feature would change
the JSON key order every other module emits. The shared library crates are
`abi` and `regex_engine` (the `fancy-regex` engine behind `re`/`regex`).
`ffi` is the required native-call engine — a `staticlib` linked into the
interpreter through `lynxer/ffi_abi.h`, not a stdlib module. It is built on the
`libffi` crate, so `cargo` and `libffi` headers are required to build the
interpreter; see
[native-module-abi.md](native-module-abi.md#the-native-call-engine). There is no
CMake staging step and no `third_party/` directory: TLS is `rustls` (no system
OpenSSL) and the HTTP/WebSocket stack is pure Rust.

`venv` and the OS-native GUI/turtle modules are intentionally excluded — see
[limitations.md](limitations.md). The [graphics](stdlib/graphics.md) module
covers the immediate-mode drawing/window/UI space with macroquad.

## Compiling a program

`--compile` produces one self-contained executable that embeds the program,
every transitively imported `.lynx` source and `.so` library, plus anything added
with `--include`:

```bash
lynxer/lynxer --compile app.lynx extras/helpers.lynx \
        --include vendor/libcustom.so --include assets/message.txt -o app
```

The first `.lynx` file is the program; further `.lynx`/`.so` inputs are embedded
and importable by name. A non-`.lynx`/`.so` include is embedded as data and read
with `bundledFile(name)` / `bundledFiles()`. See [CLI.md](CLI.md#compile-to-an-executable).

## Adding a stdlib module

1. Write the backend. A C++ module is `stdlib/<name>.cpp` exporting
   `lynxer_module_init_v1` and one `extern "C"` function per entry; it is picked
   up automatically by the `stdlib/*.cpp` wildcard. A Rust module is a crate
   root at `rust/<name>/src/lib.rs`, declared as a `cdylib` example target in
   `rust/Cargo.toml`, exporting the same entry point plus one
   `#[no_mangle] extern "C"` op per entry (the `lynxer_abi` crate provides the
   packing, panic guards, and registration helper); add it there and to
   `LYNXER_RUST_MODULE_NAMES` in the root Makefile. See
   [native-module-abi.md](native-module-abi.md).

   **An op generated by a Rust `export_*!` macro must use a packed signature** —
   `cdecl:int64(...)`, `cdecl:float64(...)`, or `cdecl:cstring(...)` — never a
   fixed shape such as `cdecl:int64(int64)`. The `export_*!` macros generate a
   four-scalar packed prototype, so a fixed-shape declaration calls the symbol
   through the wrong C prototype and **segfaults on the first call**, with no
   build-time warning. A hand-written Rust op can use
   `cdecl:v2:value(value)` for typed aggregates; see
   [native-module-abi.md](native-module-abi.md#versioned-typed-aggregate-values).

2. Write `stdlib/<name>.lynx`. Its `setup()` imports the library with
   `importAs("<name>.so", "native<Name>")` and forwards each function as
   `fn f(...) { return nativeName.f(...); }`. Start the file with a
   line containing exactly `////`, then the description, then another `////`;
   `lynxer --list-stdlibs` prints that block.

3. Add `examples/stdlib_<name>.lynx` plus a sibling `stdlib_<name>.expected`.
   The suite runs every `examples/stdlib_*.lynx` and diffs it against its
   `.expected` output.

4. Run `make testLynxer`. It runs
   `lynxer/scripts/check_module_contracts.py`, which compares the wrapper
   against the backend: every `native<Alias>.<op>(...)` call must name a
   registered op, and for a Rust backend every `args.<kind>(i)` read must be in
   range for the arguments the wrapper passes. This catches contract mismatches
   a fixture cannot — a fixture records what the code does, so it will happily
   assert a broken module whose behaviour it reproduces.

See [extending.md](extending.md) and [stdlib-contracts.md](stdlib-contracts.md)
for the full checklist and the contract.

## Environment variables

| Variable | Effect |
|----------|--------|
| `LYNXER_OPT_REPORT=1` | Print the AST optimizer's transformation counts to stderr after the run |
| `LYNXER_GAME_HEADLESS=1` | Run the `game` module without opening a window |
| `LYNXER_GRAPHICS_HEADLESS=1` | Run the `graphics` module without opening a window |
| `LYNXER_SOUND_NULL=1` | Run the `sound` module without opening an output device |
| `LYNXER_SKIP_DISPLAY=1` | `make testLynxer` omits the two window-path game/graphics fixtures; CI runs them headless instead |

## Function declarations

Declare functions with `fn`. `main()` is required; `setup()` is optional.
Functions may appear before or after either entry point, and nested functions
can be called through their parent path:

```lynx
fn setup(){}

fn double(int value) -> int {
    return value * 2;
}

fn parent() {
    fn nested() {
        println(double(21)); // 42
    }
    nested();
}

fn main(){
    parent.nested();
}
```

Use a bare function name in its own module and `<module>.<function>(...)` after
importing another module. The old `global`, `local`, and `func` declaration
keywords remain accepted with deprecation warnings; see
[functions.md](functions.md#deprecated-declaration-keywords).

## Sister projects

These projects live in this repository but have their own sources and docs.

**Wynxer** — a web language that compiles to JS/WASM, HTML and CSS, with
`.wpf` pages and typed Lynxer-style syntax (no `let`).

| Document | What it covers |
| --- | --- |
| [wynxer.md](wynxer.md) | Overview, quick start and project layout |
| [wynxer-language.md](wynxer-language.md) | Types, functions, control flow, structs, enums, macros |
| [wynxer-wpf.md](wynxer-wpf.md) | The `.wpf` page format and all 56 element kinds |
| [wynxer-cli.md](wynxer-cli.md) | CLI commands, `.wynxcfg` and error format |
| [wynxer-errors.md](wynxer-errors.md) | Wynxer error codes (WE001–WE025) |
| [wynxer-js-abi.md](wynxer-js-abi.md) | JS interop ABI and Node/npm packages |

**Bobcat** — standalone IDEs extracted from Lynxer's editors, with the
originals left in place.

| Document | What it covers |
| --- | --- |
| [bobcat.md](bobcat.md) | Overview and relationship to Lynxer |
| [bobcat-cli.md](bobcat-cli.md) | Terminal IDE: keys, engine detection, build/run |
| [bobcat-ide.md](bobcat-ide.md) | Native GUI IDE: features and runtime dependency |
