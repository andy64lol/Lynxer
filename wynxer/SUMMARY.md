# Wynxer implementation summary

Wynxer is the web-language sister project to Lynxer. It is a separate Rust
crate (`wynxer/`) with its own binary, tests, packaging and documentation.

## Pipeline

```text
.wpf  ──► wpf::parse ──► ir::lower_wpf ──► backend::html ──► build/*.html
.wynx ──► parser ──────► backend::js ──────────────────────► build/app.js
.wpf  ──► ir::lower_wpf ──► backend::css ───────────────────► build/styles.css
```

Components are expanded during IR lowering, so the HTML and CSS backends only
see plain element trees. Every page is emitted: the first as `index.html`, the
rest as `<page>.html`.

## Implemented surface

- Lexer, recursive-descent parser and AST (typed declarations, no `let`;
  functions, control flow, structs, enums, macros, JS ABI builtins).
- WPF parser: imports, pages, nested layout, bindings, events, styles, local
  scripts and components (file-level and page-level).
- IR with component expansion and positional parameter substitution.
- HTML backend (escaping, media `src`/`alt`, inputs, links, bindings,
  generated layout classes), CSS backend (tokens, theme, layout, responsive
  breakpoint) and JS backend.
- `build`, `check`, `run`, `serve`, `init`, `parse`, `ast`, `lint`, `format`,
  `elements`, `--wpf`, `--compile`, `--no-opt`, `--debug`, `--lsp`,
  `--add`/`--remove`, IDE launchers and install/uninstall.
- `check` validates nested elements, components, arity, ids, scripts and
  handler names. The dev server resolves clean URLs and rejects `..`.
- Unit tests for the lexer, parser, WPF, IR, HTML/CSS/JS backends, lint,
  formatter, config, init, targets and build/serve helpers; snapshot tests for
  generated HTML/CSS/JS; parser fuzz smoke test and an optional browser E2E
  script.

## Known gaps

See [docs/limitations.md](docs/limitations.md) and [todo.md](todo.md):
full type checker, richer LSP, named component arguments/slots, routing,
watch/live reload, real VLQ source maps, WPF formatting, WASM build
integration, recursive asset handling and stricter accessibility/i18n
tooling.
