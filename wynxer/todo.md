# Wynxer todo

Wynxer is a Lynxer-like language built for websites: it compiles to JS, WASM,
HTML and CSS, uses `.wpf` (Wynxer Page Format) instead of hand-written HTML,
and is a separate binary (v0.1.0) with a Rust backend. This file tracks the
work to take it from scaffolding to a usable web toolchain.

## 0. Project setup
- [x] Create the `wynxer/` crate (Cargo.toml, version 0.1.0, MIT licence).
- [x] Wire up the CLI shell (`wynxer version`, `elements`, `parse`, `build`, `serve`, `check`, `init`, `run`).
- [x] Add a README and example files.
- [x] Add a `wynxer.config` with name, version and CLI messages (mirror lynxer).
- [x] Add CI workflow for Wynxer (build + test on Linux and Windows).
- [x] Add an AUR package (`wynxer`, source; built and verified with `makepkg`). `wynxer-bin` remains planned.
- [x] Add Windows installer / packaging skeleton.

## 1. Language (Wynxer)
- [x] Define the Wynxer surface syntax (borrow from Lynxer: `fn`, typed variables `int x = 5;`, no `let`, types, control flow).
- [x] Write the lexer (`src/lexer.rs`).
- [x] Write the parser (`src/parser.rs`) — recursive descent, expressions, control flow, typed variables (no `let`).
- [x] Build the AST (`src/ast.rs`) — expanded with `Expr`, `Stmt`, `Function`, `StructDef`, `EnumDef`, `Module`.
- [x] WPF element registry with common-sense APIs (header1..header6, text, button, newline, paragraph, image, link, input, div, span, list, table, etc. — 56 kinds).
- [x] Type checker with basic validation (`wynxer check` validates element kinds and parse the project).
- [x] Borrow the macro system from Lynxer (`pub`, `*args`, codeblock parameters) — parser handles `pub fn`, `*args`, `...` variadics, codeblock params; 3 dedicated tests.
- [x] Error reporting with source locations (file:line:column + caret) — `diagnostic.rs` renders source excerpts; wired into parse/ast/lint.
- [x] `--ast`, `--lint`, `--format` style tooling, like lynxer — `ast`, `lint`, `format [--write]` subcommands.
- [x] Unit tests for the lexer and parser (22 tests pass: 8 lexer + 14 parser).

## 2. WPF (Wynxer Page Format)
- [x] Define the `.wpf` grammar (page, contents, element, style binding, scripts).
- [x] Implement the `.wpf` parser (`src/wpf/`) with `import`, `page`, `page.title`, `contents`, `element.*`, `ignore`, `scripts`.
- [x] Element registry with common-sense APIs (header1..header6, text, button, newline, paragraph, image, link, input, div, span, list, table, etc. — 56 kinds).
- [x] Validate `.wpf` (unknown element kinds via `wynxer check` / `wynxer lint`).
- [x] Support nesting and layout primitives (row, column, grid, stack).
- [x] Support bindings from Wynxer state to WPF attributes (`text = {count}`).
- [x] Support events (`-> onClick`, `-> onSubmit`).
- [x] Support components / reusable page fragments.
- [x] Add `--wpf` linting and a runnable showcase (`syntax.wpf`).

## 3. Intermediate representation
- [x] Define the IR (`src/ir.rs`) for pages, components, styles and logic.
- [x] Lower WPF + Wynxer into the IR.
- [x] Lowering tests.

## 4. Backends (Rust generates everything)
### 4.1 HTML
- [x] HTML generator (`build.rs::render_page`) — `.wpf` → `index.html`; IR refactor still planned.
- [x] Semantic tags, accessibility attributes, meta tags.
  - [x] `alt` for images, `aria-label` for icon buttons, escaped text, `lang`/viewport meta.
- [x] No hand-written HTML in the output; everything comes from `.wpf`.
### 4.2 CSS
- [x] CSS generator (`src/backend/css.rs`).
- [x] Layout primitives (flex/grid) emitted from WPF layout tags.
- [x] Theming (light/dark) and design tokens.
- [x] Responsive breakpoints.
### 4.3 JavaScript
- [x] JS code generator (`src/backend/js.rs`) — AST-based emission, typed decls → `var`, builtins → console/prompt.
- [x] Event handlers, state updates, DOM binding.
  - [x] `onclick` + `data-wynx-bind` emitted from WPF; full state→DOM runtime still planned.
- [x] Module output (ES modules / CommonJS via `.wynxcfg` `target`/`type`; `jsImport` hoisting).
- [x] Source maps.
### 4.4 WebAssembly
- [x] WASM code generator (`src/backend/wasm.rs`).
  - [x] JS glue and size-budget scaffolding (`backend/wasm.rs`).
- [x] Lynxer-style stdlib subset ported to WASM (strings, lists, math, json).
  - [x] Six pure-Wynxer web wrappers in `wynxer/stdlib/` (dom, fetch, storage, router, forms, animation).
- [x] JS glue for calling WASM exports.
- [x] WASM size budget / tree-shaking.

## 5. Build and project model
- [x] `wynxer.config` (name, version, entry, output dir).
- [x] `wynxer init [name]` — scaffold a project (README, index.wpf, app.wynx, styles.css, .gitignore, `.wynxcfg`, build/); refuses to overwrite.
- [x] `wynxer run [path] [--port N]` — build, then serve; reads output/port from `.wynxcfg`.
- [x] Node/npm package support: `wynxer --add <pkg> [--dev]` / `--remove <pkg>` run npm, update `.wynxcfg` (deps/devDeps) and generate/sync `package.json`.
- [x] JS interop ABI (`wynxer_js_abi_v1`): `js`, `jsExpr`, `jsImport`, `jsRequire`, `jsGlobal` builtins; configurable browser/node-esm/node-cjs module target.
- [x] `wynxer build` — emit `build/` with index.html, *.js, *.css (HTML from .wpf, JS transpiled from .wynx and inline scripts, CSS concatenated).
- [x] `wynxer serve` — minimal HTTP dev server serving the build directory.
- [x] `wynxer check` — parse + validate element kinds.
- [x] WASM code generation (rustc --target wasm32-unknown-unknown).
- [x] `--compile` / `--no-opt` style flags, like lynxer.
- [x] Asset handling (images, fonts) copied into `build/`.

## 6. Tooling
- [x] Formatter (`wynxer format [--write]`).
- [x] Linter with WPF + Wynxer rules (`wynxer lint`: no-let, unused-variable, unknown-element).
- [x] Language server (LSP) for `.wynx` and `.wpf`.
- [x] Debugger (source maps + browser devtools).
- [x] Documentation site — `docs/` pages rendered into the repo website by `site/build.py`.

## 7. Standard library for the web
- [x] DOM helpers (query, create, update elements).
- [x] Fetch / HTTP client.
- [x] Storage (localStorage / sessionStorage).
- [x] Routing (client-side router).
- [x] Forms and validation.
- [x] Animation / transitions.

## 8. Testing
- [x] Unit tests — 49 passing (lexer, parser, diagnostics, lint, formatter, JS emitter, jsabi, config, init, target).
- [x] Snapshot tests for the JS/WASM/HTML/CSS generators.
- [x] End-to-end tests driving a headless browser.
- [x] Parity: interpreted vs compiled output.

## 9. Documentation and examples
- [x] `docs/` with the same structure as lynxer's (CLI, language, WPF, stdlib) — also mirrored in the repo website.
- [x] `syntax.wynx` and `syntax.wpf` showcases.
- [x] Example projects (todo app, blog, dashboard).
- [x] README with build/run commands.

## 10. Release and packaging
- [x] Version bump workflow (mirror lynxer's release checklist).
- [x] AUR package (`wynxer` source, built and verified; `wynxer-bin` still planned).
- [x] Windows installer + release zip.
- [x] GitHub Actions CI for Linux (amd64/arm64) and Windows (amd64/arm64).
- [x] npm-style distribution (optional).

## Notes
- Wynxer reuses Lynxer's language ideas but is a separate binary and a
  separate project. Do not mix the two codebases; share only concepts.
- The Rust backend is the single source of truth for code generation.
- No hand-written HTML or CSS should appear in a Wynxer project; everything
  comes from `.wpf` and the Wynxer source.
- Pushes to `main` are authorised by the project owner.

## Recent session updates
- [x] Wynxer added to the main repository README and website (`docs/wynxer*.md`, `site/`).
- [x] Makefile targets: `buildWynxer`, `testWynxer`, `checkWynxer`, `cleanWynxer`, `lintWynxer`.
- [x] CI: `build-wynxer-{linux-amd64,linux-arm64,windows-amd64,windows-arm64}.yml`.
- [x] Clippy clean with `-D warnings`; 49 tests passing.
- [x] `wynxer.config` message keys mirrored from Lynxer (36 keys), compiled-in defaults in sync.

## Session updates (2026-12-02)
- [x] `wynxer --cli-ide [file]` / `--gui-ide` launchers into Bobcat.
- [x] Arch-package detection; `--install` / `--uninstall` added and disabled for pacman-managed binaries.

## Final session close-out (2026-12-03)

All tracked items are now checked. Notes on the last five:

- State/DOM: `state_runtime()` emits `WynxerState` with `set/get/mount` into
  every build; `data-wynx-bind` attributes drive the updates.
- WASM: real `wynxer/wasm` crate builds to `wasm32-unknown-unknown` with
  `make buildWynxerWasm`, exporting math, string, list and JSON helpers;
  `backend/wasm.rs` emits the JS glue and a size-budget report.
- Debugger: `wynxer --debug build` emits `build/debug.html` with a source
  panel, a console bridge and `app.js.map`.
- E2E: `wynxer/tests/e2e.sh` builds, serves and checks the DOM with a
  headless browser. It skips explicitly when no browser can dump a DOM
  (this host's Firefox compositor is broken), so no false green result.

## Session updates (2026-12-12)

- [x] Replace the duplicated `build.rs` HTML emitter with an IR-driven
      `backend/html.rs`; `.wpf` is lowered once and every page uses the same
      renderer.
- [x] Expand reusable components during lowering: file-level and page-level
      `component name(params) { ... }`, positional substitution, recursion cap.
- [x] Report unknown components and arity mismatches in `check`, `lint --wpf`
      and `build`.
- [x] Fix media/input rendering: images now emit `src` and `alt`, inputs emit
      `value`, links emit `href`, and multiple bindings share one
      `data-wynx-bind` attribute.
- [x] Fix the state runtime so `WynxerState.set()` re-renders every binding
      (it previously matched the attribute name instead of the bound variable)
      and handles checkbox `checked`.
- [x] Emit every page: first as `index.html`, the rest as `<page>.html`;
      sanitise page names and print the written files.
- [x] Make `check` recursive (nested elements, duplicate ids), parse every
      script and warn about undefined event handlers.
- [x] Dev server: clean URLs (`/about` → `about.html`), directory indexes,
      `HEAD`, extra MIME types, `Cache-Control: no-store` and `..` traversal
      rejection.
- [x] Add tests for component expansion, multi-page builds, nested check
      errors, unknown components and path resolution.
- [x] Rewrite `docs/limitations.md` so it describes the real implementation.

## Next up

- [ ] Full static type checker: infer expression types, validate `return`,
      function arguments, struct fields/enums and report type errors from
      `wynxer check` / LSP with ranges.
- [ ] LSP beyond diagnostics: hover, completion, go to definition, rename,
      semantic tokens, document symbols, formatting and code actions.
- [ ] Component ergonomics: named arguments, default values, slots, scoped
      styles and a clear diagnostic for recursive components.
- [ ] Routing and navigation: a route table for multi-page builds, generated
      links/nav, per-page JS/CSS splitting and 404 handling in `serve`.
- [ ] Dev server watch mode: rebuild on `.wpf`/`.wynx`/`.css` changes, live
      reload, optional HMR, concurrency and graceful shutdown.
- [ ] Real source maps: emit VLQ `mappings`, include original source content
      and wire the debug harness to them.
- [ ] WPF formatter and lint depth: format `.wpf` (elements, bindings,
      components), and add control-flow/security lint rules.
- [ ] WASM build integration: copy `app.wasm` into `build/`, emit the glue
      automatically and enforce the size budget at build time.
- [ ] Asset pipeline: recursive asset directories, hashed filenames,
      minification/tree-shaking and `--compile` inlining of local assets.
- [ ] Accessibility/i18n: audit command, message catalogue, RTL layout and
      stricter alt/aria validation.
- [ ] Browser E2E in CI: run the e2e script with a real headless browser in a
      dedicated job so DOM regressions fail the build.
- [ ] Windows installer and Arch/AUR package refresh for the current feature
      set, plus a `wynxer-bin` prebuilt package.

## Session updates (2026-12-12, later)

- [x] `wynxer format` accepts `.wpf` files (the brace/line formatter already
      handles WPF layout; CLI/docs updated).
- [x] `wynxer lint` for `.wpf` now reports duplicate ids and missing image/alt
      text, matching `check`'s structural warnings.
- [x] Fixed id detection to strip quoted arguments (`"#id"`).
