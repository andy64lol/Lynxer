# CLI

The Lynxer executable is `lynxer`. `--install` installs it under
`/usr/lib/lynxer` and links `/usr/bin/lynxer`; `--uninstall` removes both;
otherwise run it from where it was built.

```bash
make buildLynxer
lynxer/lynxer --help
```

`--help` (or `-h`, or no arguments at all) prints the usage summary and exits
`0`. The rest of this page is the authoritative description of every flag.

## Running a program

```bash
lynxer program.lynx
lynxer --no-opt program.lynx    # run without the AST optimizer
```

Anything the parser does not recognise as a flag is treated as a **file path**,
not an option. `lynxer --bogus-flag` therefore reports
`lynxer: file not found: '--bogus-flag'` and exits `1`.

A `.lynxc` argument is rejected explicitly:
`lynxer: bytecode files are no longer supported; compile the .lynx source with --compile or --compile-legacy instead`.

## Projects

`--init` scaffolds a Lynxer project in the current directory:

```bash
mkdir my-app && cd my-app
lynxer --init            # project name defaults to the directory name
lynxer --init my-app     # or name it explicitly
```

It refuses to overwrite any file it would create. The resulting layout is:

```
README
src/main.lynx
lynxer.config
.gitignore
build/
```

`lynxer.config` is a `key = value` file (lines starting with `#` are
comments). Two keys drive the build:

| Key | Meaning |
|-----|---------|
| `entry` | Source file to compile, e.g. `src/main.lynx`. Required. |
| `name` | Executable name inside `build/`. Defaults to the entry's base name. |

`main` is accepted as an alias for `entry`. The project config is read
directly by the build commands; it does not replace the interpreter's own
`lynxer.config` that ships beside the executable.

### Customising interpreter messages

The interpreter's `lynxer.config` (loaded from the executable directory, then
`<prefix>/lib/lynxer`, then the working directory) also holds its user-facing
messages. Keys use `{0}`/`{1}` placeholders and can be edited to rebrand or
translate the CLI without rebuilding:

| Key group | Examples |
|-----------|----------|
| Version | `version`, `version.line` |
| Errors | `error.file_not_found`, `error.compile_usage`, `error.emit_library_failed`, `error.project_no_entry`, `error.requires_name` |
| Status | `status.lint_ok`, `status.compile_ok`, `status.use_instead` |
| Warnings | `warning.forever_no_break` |

Compiled-in defaults mirror the shipped file exactly, so a binary with no
config file next to it behaves identically. The full set is listed in
[`lynxer/lynxer.config`](https://github.com/andy64lol/Lynxer/blob/main/lynxer/lynxer.config).

```bash
lynxer --build   # compile `entry` into build/<name> only
lynxer --run     # compile, then execute build/<name> and pass through its exit code
```

Both commands require a `lynxer.config` in the working directory and take no
arguments. `--run` returns the program's exit status. **All build artifacts
live inside `build/`** — nothing is written next to the sources.

## Install / uninstall

`lynxer --install` and `--uninstall` are available for a standalone build.
When the running binary comes from an Arch Linux package (`/usr/...` plus a
matching pacman local-database entry), both commands are hidden from `--help`
and refuse to run — pacman owns those files. Set `LYNXER_ARCH_INSTALL=1` to
force that mode when testing a staged binary.

## IDE launchers

The IDEs were moved into the standalone [Bobcat](bobcat.md) project, but the
interpreter keeps the old flags as launchers:

| Command | What it does |
|---------|--------------|
| `lynxer --gui-ide` | Launch the Bobcat native GUI IDE, passing this interpreter via `--lynxer` |
| `lynxer --cli-ide [file.lynx]` | Launch the Bobcat terminal IDE, optionally opening a file |

Both resolve the unified `bobcat` binary from `BOBCAT_IDE` (or the legacy
`LYNXER_IDE`), beside the interpreter, under `<prefix>/lib/lynxer`, or from
`bobcat/target/{release,debug}`, and pass `--gui` or `--cli` respectively.
See [ide.md](ide.md).

## The AST optimizer

Before execution Lynxer rewrites the parsed program: constant folding,
short-circuit simplification of constant `and`/`or`, and dead-branch
elimination for a constant `if`, `while (false)`, and `iterate (0)`. The pass is
semantics-preserving, so output and exit codes are identical with and without
it. `--no-opt` (or `-no-opt`) disables it for the run; a **compiled** executable
ignores its command line and always optimizes.

`LYNXER_OPT_REPORT=1` prints one line of transformation counts to stderr after
the program runs, for example
`optimizer: constant folds=10, short-circuits=2, dead branches=3`.

## Checking syntax

```bash
lynxer --lint program.lynx
```

`--lint` parses the file and runs conservative static checks without executing
it. It checks known initializer, assignment, return, call, method, and
constructor types; argument counts; unreachable statements; unused local
variables and parameters; and conversions that may lose information. Warnings
are printed but do not fail lint; static errors and syntax errors exit `1`.
Values and external calls whose types cannot be known are left to runtime
checks. A clean file prints `Lint OK: <path> (0 warning(s))` and exits `0`. It
requires exactly one file; otherwise it prints
`lynxer: --lint requires exactly one file argument`.

## Debugging

```bash
lynxer --debug program.lynx
```

The debugger pauses before the first source statement. Commands are `step`,
`continue`, `break [file:]line`, `delete [file:]line`, `locals`, `print name`,
`backtrace`, `frame n`, and `detach`. Breakpoints may be set at the initial
pause before continuing. `step` enters function calls; `frame 0` selects the
currently stopped frame, with larger indexes moving toward its callers.

## Printing the AST

```bash
lynxer --ast program.lynx
```

`--ast` lexes and parses the file and prints the resulting tree without running
it: the header `Lynxer AST` / `===========`, then a position-free, indented
dump of every top-level function and its statements. Source line/column are
omitted. A syntax error is reported with its source location and exits `1`; the
flag requires exactly one file argument.

The tree uses Lynxer's own node and field names, so it is not byte-comparable
to an earlier implementation's `--ast`. Named-type declarations (`struct`,
`template`, `class`, `enum`) are parse-time metadata held in the type registry
rather than part of the returned program, so `--ast` shows the executable AST
only.

## Formatting

```bash
lynxer --format program.lynx
lynxer --format-oneline program.lynx
```

Both rewrite the file **in place**. `--format` gives canonical spacing and
four-space indentation; `--format-oneline` collapses everything onto a single
physical line, turning each `//` comment into the delimited `///...///` form so
it survives next to code. Comments — line and `///`/`////` blocks — are
preserved verbatim, and formatting is idempotent (running it twice changes
nothing). The file is parsed first, so a syntax error is reported with its
source location and the file is left untouched. Each flag requires exactly one
file argument.

The formatter never changes tokens or reorders them; it only decides spacing and
line breaks.

## Interpreter self-check

```bash
lynxer --validate-executeable
```

Runs a built-in corpus of small programs that must either run cleanly or raise a
specific source-located error, and prints `ok <name>` per case plus a summary.
It exits `1` if any check fails. It needs no external files, so it also works
from an installed binary. The alias `--validate-executable` is accepted.

## Compiling to an executable (legacy bundler)

`--compile-legacy` produces one self-contained executable that embeds the program, every
transitively imported `.lynx` module and `.so` library, and anything added with
`--include`. It is the interpreter with the program embedded, so it runs on its
own — the target machine does not need a separate Lynxer installation. There is
**no** `.lynxc` bytecode path.

```bash
lynxer --compile-legacy app.lynx -o app
lynxer --compile-legacy app.lynx helpers.lynx vendor/lib.so \
        --include assets/message.txt -o app
```

| Flag | Aliases | Effect |
|------|---------|--------|
| `--compile-legacy` | — | bundle the input files into a standalone executable |
| `--include <file>` | `-i` | embed an extra module, native library, or data file |
| `-o <name>` | `--output`, `-name`, `--name` | name the output executable |

For direct native machine-code compilation (no bundling), use `--compile` (see "Native compiler" below).

The first `.lynx` input is the program; any further `.lynx` or `.so` input is
embedded and importable by name. A `--include` file that is not `.lynx`/`.so` is
embedded as data and read from the program with `bundledFile(name)` /
`bundledFiles()`; see [builtins.md](builtins.md#bundled-files). Without `-o`, the
output is named after the program (`app.lynx` → `app`).

The result is a native executable for the host platform — on Linux, a standalone
ELF. Inside it, `--no-opt` has no effect: the payload is always optimized.

## Emitting a C ABI library

`--emit-library` builds a shared library (`.so` on Linux, `.dll` on Windows)
that exposes a program's top-level `export`s as C symbols other languages can
call. It needs a C++ compiler and the matching embedding runtime
(`liblynxer.so`, or `lynxer.dll` plus its `.dll.a` import library on Windows),
so **Lynxer must be built first** (`make buildLynxer`); the feature is
unavailable from an unbuilt tree and fails with `build Lynxer first` when the
runtime is missing. The emitted library embeds the program and needs only that
runtime at run time. On Windows, put `lynxer.dll` beside the host executable or
on the DLL search path. See [embedding.md](embedding.md) and
[windows.md](windows.md).

```bash
lynxer --emit-library app.lynx -o libapp.so
lynxer --emit-library app.lynx --include helpers.lynx -o libapp.so
lynxer --emit-library app.lynx -o app.dll        # Windows
```

| Flag | Aliases | Effect |
|------|---------|--------|
| `--emit-library` | `--shared-library`, `-emit-library` | build an exporting shared library |
| `--include <file>` | `-i` | embed an extra module, native library, or data file |
| `-o <path>` | `--output` | name the output library |
| `--runtime <path>` | — | use an explicit embedding runtime (`liblynxer.so` or `lynxer.dll`) |
| `--cc <compiler>` | — | C++ compiler used to build the library |

See [embedding.md](embedding.md) for the `export` syntax and the C ABI mapping.
Alongside the library, `--emit-library` writes a header with the exported
prototypes (`libapp.so` → `libapp.h`); on Windows it also writes a `.dll.a`
import library. `make sdk` stages `lynxer.h`, `ffi_abi.h` and the runtime under
`lynxer/build/sdk/{include,lib,bin}`.

## Listing the standard library

```bash
lynxer --list-stdlibs
```

Aliases: `--stdlibs`, `-stdlibs`, `-list-stdlibs`. It lists every module in the
interpreter's `stdlib/` directory together with its `////` docstring, and exits
`1` with `No stdlib directory found.` when that directory is missing. See
[modules.md](modules.md) for the docstring format.

## Version, help, easter egg

| Flag | Aliases | Effect |
|------|---------|--------|
| `--version` | `-v`, `-version`, `--v`, `--ver`, `-ver` | print `Lynxer <version>` |
| `--help` | `-h` | print the usage summary |
| `--easterEgg` | `-easterEgg`, `--idklmao`, `-wnwnerbcyunwrbygnubeuyxnqybxun` | print the easter egg |

The version string comes from the `version` key in `lynxer/lynxer.config`
(currently `0.1.9b4`).

## Installing

```bash
sudo lynxer --install      # install into /usr/lib/lynxer, link /usr/bin/lynxer
sudo lynxer --uninstall    # remove the installed interpreter
```

`--install` copies the running executable (resolved through `/proc/self/exe`),
its `stdlib/` directory and `lynxer.config` into a self-contained tree under
`/usr/lib/lynxer`, then creates the symlink `/usr/bin/lynxer` to the real
binary. The symlink resolves through `/proc/self/exe`, so the installed
interpreter finds its stdlib from any working directory — `lynxer app.lynx`
works with no build tree present. Set `LYNXER_PREFIX` to use a prefix other than
`/usr` (for example `LYNXER_PREFIX=$HOME/.local`), and pass the same value to
`--uninstall`. Without write permission it prints the failure and a `sudo` hint
and exits `1`. `--uninstall` removes the symlink and the tree; when neither is
present it reports why and exits `1`.

On Windows the default prefix is `%LOCALAPPDATA%\Programs\Lynxer`, the launcher
is a copy (`bin\lynxer.exe`) rather than a symlink, and the installed binary is
`lynxer.exe`. See [windows.md](windows.md).

## Environment variables

| Variable | Effect |
|----------|--------|
| `LYNXER_STDLIB=/path/to/stdlib` | use an existing directory for the bundled stdlib and `--list-stdlibs` |
| `LYNXER_OPT_REPORT=1` | print the optimizer counts to stderr after the run |
| `LYNXER_GAME_HEADLESS=1` | run the `game` module without opening a window |
| `LYNXER_GRAPHICS_HEADLESS=1` | run the `graphics` module without opening a window |
| `LYNXER_SOUND_NULL=1` | run the `sound` module without opening an output device |
| `LYNXER_COLOR=always|never|auto` | force or disable coloured CLI messages |
| `FORCE_COLOR=1` / `CLICOLOR_FORCE=1` | force coloured CLI messages |
| `NO_COLOR=1` | disable coloured CLI messages, even when forced |

`LYNXER_SKIP_DISPLAY=1` is a **build/test** variable, not a run-time one: it
omits the two window-path game/graphics fixtures from `make testLynxer`. CI does
not set it: the graphics and game fixtures run headless there. See
[install.md](install.md#environment-variables).

If `LYNXER_STDLIB` is unset, empty, or does not name an existing directory,
Lynxer uses its normal executable-relative stdlib lookup. Imports still check
project and local stdlib paths before this bundled-stdlib location; see
[modules.md](modules.md#search-order).

## See also

- [install.md](install.md) — build commands and artifacts.
- [modules.md](modules.md) — imports and `--compile-legacy` bundling resolution.

## Native compiler (`--compile`)

`--compile` compiles a `.lynx` program directly to native machine code (no
interpreter bundling). This is the M1 native compiler subset.

```bash
lynxer --compile app.lynx -o app
lynxer --compile app.lynx --arch x86_64 -o app
lynxer --compile app.lynx --arch aarch64 -o app-arm64
lynxer --compile app.lynx --arch windows-x64 -o app.exe
lynxer --compile app.lynx --arch windows-arm64 -o app-arm64.exe
lynxer --compile app.lynx --verbose -o app
```

Options:

| Flag | Purpose |
| ---- | ------- |
| `--compile <file.lynx>` | native-compile source to machine code (aliases: `--compile-native`, `--compile-new`) |
| `--arch <target>` / `--target <target>` | `x86_64`, `aarch64`, `windows-x64`, `windows-arm64` (default: host target) |
| `-o <file>` / `--output <file>` | output executable name |
| `--verbose` / `-v` | print compilation summary (input/target/output) |
| `--emit-ir <file.lynx>` | dump compiler IR and exit (debugging) |

Supported M1 subset: integer/bool/string literals, vars/assignment, arithmetic
and comparisons, `if/else`, `while/doWhile/for/range for/forever/iterate`,
`break/continue`, functions/return/calls, `print/println`, and core low-level
memory builtins on Linux x86-64 native backend (`memoryAllocate/Read/Write/Copy/Set/Free` etc.).
Unsupported constructs produce semantic/lowering diagnostics. The interpreter
(`lynxer <file.lynx>`) remains independent.

Legacy bundling compiler (old behavior) is available as `--compile-legacy`.
