# Wynxer CLI

The `wynxer` binary is built from `wynxer/` with `cargo build --release`.

## Commands

| Command | What it does |
| --- | --- |
| `wynxer` / `wynxer version` | Print the version (`wynxer 0.1.0`) |
| `wynxer --version` | Same |
| `wynxer elements` | List all 56 element kinds |
| `wynxer parse <file>` | Parse a `.wpf` or `.wynx` file and print its structure |
| `wynxer ast <file>` | Dump the full parsed AST |
| `wynxer build [path]` | Generate `build/index.html`, every additional `<page>.html`, `app.js`, `styles.css` |
| `wynxer check [path]` | Parse + validate nested elements, components, ids, scripts and handler names |
| `wynxer serve [path] [--port N]` | Serve the build directory with clean URLs (`/about` → `about.html`), `HEAD` support and `..` rejection |
| `wynxer run [path] [--port N]` | Build, then serve on the port from `.wynxcfg` |
| `wynxer init [name]` | Scaffold a project (refuses to overwrite) |
| `wynxer lint <file>` | Lint a script/page |
| `wynxer format <file> [--write]` | Format a `.wynx` or `.wpf` file (stdout or write back) |
| `wynxer --add <pkg>... [--dev]` | npm install + record in `.wynxcfg` |
| `wynxer --remove <pkg>...` | npm uninstall + update config |

## Project scaffolding

`wynxer init my-app` creates:

```
my-app/
  .wynxcfg        # settings (name, entry, script, output, port, deps, node, type)
  package.json    # generated from .wynxcfg for npm/node tooling
  README.md
  index.wpf
  app.wynx
  styles.css
  .gitignore
  build/
```

`.wynxcfg` uses the same `key = value` format as `lynxer.config`:

```
name = my-app
entry = index.wpf
script = app.wynx
output = build
port = 3000
deps =
devDeps =
node = 20
type = commonjs
package_manager = npm
target = browser
```

`target = browser` (default) or `node` (uses `type = module|commonjs`).
`wynxer build` keeps `package.json` in sync with the config.

## Install / uninstall

A standalone `wynxer` can install itself with `--install` into `WYNXER_PREFIX`
(default `/usr/local`) and remove that copy with `--uninstall`. When the
binary is from an Arch package (`/usr/...` plus a matching pacman database
entry), both flags are hidden from `--help` and refuse to run — use pacman.
`WYNXER_ARCH_INSTALL=1` forces the managed mode for testing.

## Build and tooling flags

| Flag | Effect |
|------|--------|
| `--compile` | Inline CSS and JS into a self-contained `build/index.html` |
| `--no-opt` | Skip the generated CSS foundation |
| `--wpf <file>` | Lint a `.wpf` file (unknown kinds, duplicate ids, missing title) |
| `--lsp` | Run the stdio language server for `.wynx`/`.wpf` |
| `--debug` | Emit `build/debug.html` with a source panel and devtools bridge |

`wynxer build` also emits `build/app.js.map` and copies image/font assets into
`build/assets/`. `--compile` and `--no-opt` are global flags, so they go before
the subcommand: `wynxer --compile build .`.

## IDE launchers

| Command | What it does |
|---------|--------------|
| `wynxer --gui-ide` | Launch the Bobcat native GUI IDE, passing this compiler via `--wynxer` |
| `wynxer --cli-ide [file]` | Launch the Bobcat terminal IDE (specialised Wynxer mode in a project directory) |

Both resolve Bobcat from `BOBCAT_IDE` / `WYNXER_IDE` or an in-tree Cargo build.
See [ide.md](ide.md) and [bobcat.md](bobcat.md).

## Errors

Parse and lint errors are reported with a source excerpt and caret:

```text
app.wynx:3:1: error: expected Semicolon
     |
   3 | }
     | ^ expected Semicolon
```

## Exit codes

`0` on success, `1` on any error.

## WebAssembly

`make buildWynxerWasm` compiles `wynxer/wasm` to `wasm32-unknown-unknown`
(2.9 KB) and stages `wynxer/app.wasm`. It exports `wynx_math_add`,
`wynx_math_mul`, `wynx_math_sqrt`, `wynx_str_length`, `wynx_str_equal`,
`wynx_list_sum` and `wynx_json_valid`; `backend/wasm.rs` emits the JS glue
that instantiates it via `WebAssembly.instantiate`.

## Debugging

`wynxer --debug build .` emits `build/debug.html` alongside the normal output:
an inline source panel, a console bridge that reports source-map locations on
errors, and `build/app.js.map`. Open it in a browser with devtools enabled.
`wynxer/tests/e2e.sh` builds, serves and checks the rendered DOM with a
headless browser; it skips with a clear message when no browser can produce a
DOM dump.
