# Wynxer todo

Wynxer is a Lynxer-like language built for websites: it compiles to JS, WASM,
HTML and CSS, uses `.wpf` (Wynxer Page Format) instead of hand-written HTML,
and is a separate binary (v0.1.0) with a Rust backend. This file tracks the
work to take it from scaffolding to a usable web toolchain.

## Notes
- Wynxer reuses Lynxer's language ideas but is a separate binary and a
  separate project. Do not mix the two codebases; share only concepts.
- The Rust backend is the single source of truth for code generation.
- No hand-written HTML or CSS should appear in a Wynxer project; everything
  comes from `.wpf` and the Wynxer source.
- Pushes to `main` are authorised by the project owner.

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

## Done

- 0. Project setup
- 1. Language (Wynxer)
- 2. WPF (Wynxer Page Format)
- 3. Intermediate representation
- 4. Backends (Rust generates everything)
- 5. Build and project model
- 6. Tooling
- 7. Standard library for the web
- 8. Testing
- 9. Documentation and examples
- 10. Release and packaging
- Recent session updates
- Session updates (2026-12-02)
- Session updates (2026-12-12)
- Session updates (2026-12-12, later)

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
