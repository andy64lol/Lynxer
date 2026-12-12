# Limitations

Wynxer is usable for small sites, but it is still pre-1.0. This page lists
what works and what is deliberately unfinished, so the documentation matches
the code.

## Implemented

- Lexer, recursive-descent parser and AST for the Wynxer language: typed
  declarations (no `let`), functions, `if`/`elif`/`else`, `while`, `for`,
  `try`/`catch`, structs, enums, macros and the JS ABI builtins.
- `.wpf` parser with pages, nested layout, bindings, events, styles, local
  scripts and reusable components (file-level and page-level).
- IR lowering with component expansion and parameter substitution.
- HTML backend (semantic tags, escaping, images with `src`/`alt`, inputs,
  links, bindings, generated layout classes), CSS backend (tokens, light/dark
  theme, flex/grid primitives, responsive breakpoint) and JS backend.
- Every page is emitted: the first as `index.html`, the rest as
  `<page>.html`. `--compile` inlines CSS and JS per page.
- `check` validates nested element kinds, components, arity, duplicate ids,
  script syntax and event-handler names.
- `lint`, `format`, `--wpf`, `--ast`, `--lsp` language server with parse
  diagnostics, dev server with clean URLs and a traversal guard.
- State/DOM runtime for `data-wynx-bind`, WASM glue (the binary itself comes
  from the separate `wynxer/wasm` crate) and a debug harness.

## Not implemented yet

- **Static type checker.** Types are parsed and emitted where relevant, but
  there is no inference or type-error reporting. `check` is structural.
- **Full LSP.** Only diagnostics are published. Hover, completion, go to
  definition, rename, semantic tokens, formatting and code actions are
  missing.
- **WASM in `build`.** The backend emits glue and a size-budget report; the
  `wasm32-unknown-unknown` binary is built by `make buildWynxerWasm` and is
  not copied into `build/` automatically.
- **Rich components.** Positional parameters only: no named arguments,
  default values, slots or scoped styles. Component recursion is capped at 32
  levels and reported only as silently missing output.
- **Multi-page routing.** Pages are emitted as files, but there is no route
  table, navigation generation or per-page bundle splitting.
- **Dev server polish.** No file watching, rebuild-on-change, live reload,
  HMR, compression, TLS or directory listings. Requests are handled one at a
  time.
- **Source maps.** `app.js.map` carries a line index (`wynxerLines`), not a
  standards-compliant VLQ source map that browsers can fully use.
- **Formatter.** Formats `.wynx` scripts only; `.wpf` formatting and comment
  preservation through the parser are not available yet.
- **Lint depth.** Rules are textual/structural (`no-let`, unused local,
  unknown element/component). There is no control-flow, type or security
  analysis.
- **Assets and bundling.** Only recognised files at the project root are
  copied to `build/assets`; nested asset directories, fonts in subfolders,
  minification and tree-shaking are not handled.
- **Accessibility and i18n.** Basic `alt`, `aria-label`, `lang` and semantic
  tags are emitted, but there is no audit tooling, message catalogue or
  right-to-left layout support.
- **End-to-end browser tests.** `wynxer/tests/e2e.sh` skips explicitly when no
  browser can dump a DOM, so CI does not guarantee browser coverage on every
  host.

See `todo.md` for the tracked work items.
