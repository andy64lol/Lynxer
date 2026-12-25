# Lynxer

![Lynxer logo](assets/lynxer.png)
![](https://img.shields.io/badge/-Custom%20programming%20language-blue?style=for-the-badge)
[![Linux AMD64](https://github.com/andy64lol/Lynxer/actions/workflows/lynxer-ci.yml/badge.svg)](https://github.com/andy64lol/Lynxer/actions/workflows/lynxer-ci.yml)
[![Linux ARM64](https://github.com/andy64lol/Lynxer/actions/workflows/lynxer-ci.yml/badge.svg)](https://github.com/andy64lol/Lynxer/actions/workflows/lynxer-ci.yml)
[![Windows AMD64](https://github.com/andy64lol/Lynxer/actions/workflows/lynxer-ci.yml/badge.svg)](https://github.com/andy64lol/Lynxer/actions/workflows/lynxer-ci.yml)
[![Windows ARM64](https://github.com/andy64lol/Lynxer/actions/workflows/lynxer-ci.yml/badge.svg)](https://github.com/andy64lol/Lynxer/actions/workflows/lynxer-ci.yml)

Lynxer is a small, statically-flavoured, C-style scripting language. Programs use
the `.lynx` extension and run on the standalone native interpreters in `lynxer/` (C++)
and `lynxer-rs/` (Rust, parity-tracking port) — no VM, no bytecode. Both can run
source directly and compile a program into a single self-contained executable.

```c
fn setup(){
    str name = input("What's your name? ");
}

fn main(){
    println("Hello, ", name, "!");
}
```

→ **[Documentation](docs/README.md)** | **[Installation](docs/install.md)** | **[Language reference](docs/language.md)** | **[Functions](docs/functions.md)** | **[Deprecated syntax](docs/deprecated.md)** | **[Macros](docs/macros.md)** | **[Standard library](docs/stdlib/)**

---

## Wynxer

[Wynxer](wynxer/README.md) is a sibling project in this repository: a
Lynxer-like language for the web. It borrows Lynxer's surface syntax —
typed variables like `int x = 5;` (never `let`), `fn` functions, control
flow, and macros — but targets websites instead of the native machine.
Wynxer compiles logic to JavaScript/WebAssembly and pages written in
`.wpf` (Wynxer Page Format) to HTML and CSS, so authors never write HTML
by hand.

It is a separate binary (version 0.1.0) with a Rust backend, built from
the `wynxer/` directory:

```bash
cd wynxer
cargo build
cargo run -- parse examples/index.wpf
cargo run -- build examples/
cargo run -- elements
```

See [wynxer/README.md](wynxer/README.md) and
[wynxer/docs/](wynxer/docs/README.md) for the full CLI, language, and WPF
references. Wynxer shares only language concepts with Lynxer — the two
codebases are independent.

---

## Bobcat

[Bobcat](bobcat/README.md) is the IDE for Lynxer and Wynxer. One binary hosts
both the **native GUI** (`bobcat --gui`) and the **terminal IDE** (`bobcat
--cli`); plain `bobcat` opens the GUI and falls back to the terminal IDE when
no display is available. Both modes shell out to `lynxer`/`wynxer` for Run,
Lint and Format; neither embeds a compiler.

```bash
make buildBobcat                          # bobcat/target/release/bobcat
bobcat                                    # GUI, or terminal IDE without a display
bobcat --cli file.lynx                    # terminal IDE
```

See [bobcat/README.md](bobcat/README.md) for keys and details.

---

## Platforms

Lynxer supports **64-bit Linux** and **64-bit Windows** on `amd64` and `arm64`.
The Linux-specific system calls in `os` (and the `sys` module) are excluded on
Windows; builds **fail early** rather than mix syscall tables. Windows builds
provide the interpreter, `--compile` (native compiler), `--compile-legacy` (bundler), the embedding runtime, and
`--emit-library` through MSYS2 MinGW-w64/CLANGARM64. See
[docs/windows.md](docs/windows.md).

---

## Status

**v0.1.9b5** — a standalone C++ implementation (`lynxer/`) and a parity-tracking Rust port (`lynxer-rs/`) with:

- a native interpreter and an AST optimizer;
- 50 standard-library modules, native (C++/Rust) backends included;
- a frozen native-module ABI for third-party backends;
- template inheritance with `extending` and `build ... named`, plus the legacy class form with `extends` and `super(...)`, first-class functions and closures, inferred generic parameters, and scoped named lambdas;
- static analysis via `--lint`, a source debugger via `--debug`, and a language server in `lynxer/lsp.py`;
- native machine-code executables via `--compile` (and legacy bundled executables via `--compile-legacy`), plus C ABI shared libraries via `--emit-library`;
- performance benchmarks via `make benchLynxer`;
- a full test suite on `amd64` and `arm64`.

Planned gaps are tracked in [docs/limitations.md](docs/limitations.md).

---

## Quick start

```bash
make build                                       # build Lynxer + Wynxer + Bobcat
./lynxer/lynxer syntax.lynx                      # run a source file
./lynxer/lynxer --compile syntax.lynx -o syntax  # native-compile to a standalone executable
./lynxer/lynxer --compile-legacy syntax.lynx -o syntax_legacy  # legacy bundled executable
./lynxer/lynxer --init                           # scaffold a Lynxer project here
./lynxer/lynxer --build                          # compile the project into build/
./lynxer/lynxer --run                            # build and run the project
./lynxer/lynxer --version                        # print the version
./lynxer/lynxer --cli-ide [file.lynx]             # launch the Bobcat terminal IDE
./lynxer/lynxer --gui-ide                         # launch the Bobcat GUI IDE
./wynxer/target/release/wynxer --cli-ide          # launch Bobcat with Wynxer support
./lynxer/lynxer --help                           # list every command

make test                                        # Lynxer + Wynxer + Bobcat suites
```

To install the interpreter system-wide (default prefix `/usr`, override with
`LYNXER_PREFIX`):

```bash
sudo ./lynxer/lynxer --install
```

---

## Language at a glance

```c
fn setup(){
    importAs("math", "m");
    const str LANG = "Lynxer";
}

fn greet(str name){
    println("Hello, ", name, "!");
}

fn main(){
    int x = 10;
    float pi = 3.14;
    bool ok = true;

    x += 5;

    if(x > 10){
        greet(LANG);
    }

    for(int i = 0; i < 3; i = i + 1){
        println(i);
    }

    // stdlib
    println(m.sqrt(144));
}
```

---

## Documentation

The documentation lives in [`docs/`](docs/README.md) and is rendered into a
static site by [`site/build.py`](site/build.py) (output under `site/`).

| Page | Contents |
|------|----------|
| [Installation](docs/install.md) | How to build and run Lynxer |
| [CLI reference](docs/CLI.md) | Complete command-line usage |
| [Language reference](docs/language.md) | Types, variables, control flow, functions, and scoping |
| [Functions](docs/functions.md) | `fn` declarations, deprecated function keywords, nested and module functions, inferred generic parameters, and caller-supplied codeblocks |
| [Deprecated syntax](docs/deprecated.md) | Migration reference for every deprecated language spelling |
| [Operators](docs/operators.md) | Arithmetic, comparison, boolean and bitwise operators, precedence, deprecated spellings |
| [Errors](docs/try-catch.md) | The `try`/`catch` statement, `raise`, and `exceptionInfo()` |
| [Type reference](docs/types.md) | Primitive, fixed-width integer, and fixed-width float types |
| [Built-ins](docs/builtins.md) | Core language functions and unmanaged memory operations |
| [Lists](docs/lists.md) | `list` and `tuple` values and their builtins |
| [importAs](docs/importAs.md) | `importAs("module", "alias")` — import under a custom name |
| [Module system](docs/modules.md) | `import()`, `importAs()`, namespaces, writing your own modules |
| [Standard library](docs/stdlib/) | Per-module documentation pages |
| [Native-module ABI](docs/native-module-abi.md) | The shared C ABI for C++ and Rust backends |
| [Extending](docs/extending.md) | Adding a module: wrapper, backend, fixture, contract |
| [Vargroups](docs/vargroups.md) | Named typed records (struct-like) |
| [Structs](docs/structs.md) | Data-only named types with positional constructors |
| [Templates](docs/templates.md) | Header constructors, `build ... named`, fields, methods, and `extending` inheritance |
| [Classes](docs/classes.md) | Deprecated class form: `init`, `new`, `extends`, and `super` |
| [Enums](docs/enums.md) | Rust-style tagged unions, payloads, and pattern matching |
| [Limitations](docs/limitations.md) | Planned implementation gaps |

---

## Links

| Resource | Link |
|----------|------|
| GitHub repository | <https://github.com/andy64lol/Lynxer> |
| Lynxer Rust port | [lynxer-rs/README.md](lynxer-rs/README.md) |
| Wynxer (web language) | [wynxer/README.md](wynxer/README.md) |
| Bobcat (standalone IDEs) | [bobcat/README.md](bobcat/README.md) |

---

## Project layout

```
lynxer/          C++ interpreter, compiler, and standard library
  *.cpp, *.hpp     Lexer, parser, runtime, optimizer, formatter, linter, CLI
  stdlib/          Pure-Lynxer and native stdlib modules (.lynx/.cpp/.so)
  rust/            Rust-backed native module sources
  tests/           Lynxer test fixtures and runners
  scripts/         Interpreter-specific test/check scripts
  examples/        Example .lynx programs
  lsp.py           Language server
lynxer-rs/       Rust port of the Lynxer interpreter (parity-tracked)
  src/             Lexer, parser, runtime, CLI, value/error handling
  tests/           Rust integration tests (including WinAPI)
  scripts/         Parity harness (C++ vs Rust fixture comparison)
  stdlib/          Rust-port stdlib assets
  README.md        Port-specific notes
  TODO.md          Port status / gaps
wynxer/          Sibling web language (separate Rust binary, v0.1.0)
  src/             Lexer, parser, AST, WPF parser, build pipeline
  docs/            CLI, language, WPF, and element references
  examples/        .wpf page, .wynx script, and stylesheet
bobcat/          IDE for Lynxer and Wynxer (one binary: GUI + terminal)
  src/             Unified entry point (--gui / --cli, display detection)
  cli/             Terminal IDE library (ratatui)
  ide/             Native GUI IDE library (iced)
docs/            Documentation (Markdown source)
  stdlib/          Per-module stdlib docs
  errors/          Generated per-error pages
site/            Static site builder and generated site output
scripts/         Repo checks/generators (error codes, error pages, Windows parity)
packaging/       Packaging metadata (AUR, npm, Windows installer)
benchmarks/      Performance benchmark programs
editors/         Editor integrations
assets/          Project images/assets
dist/            Release/build artifacts
Makefile         Top-level build, test, package, and bench targets
```

`packaging/` supports distribution and installation; `editors/` contains
editor integrations, including the Zed extension in `editors/zed`.

---

## License

MIT — [see LICENSE](LICENSE).
