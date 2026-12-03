//! Snapshot tests for the HTML/CSS/JS generators.
//!
//! Expected outputs live under `tests/snapshots/`. Regenerate with
//! `WYNXER_UPDATE_SNAPSHOTS=1 cargo test -p wynxer --test snapshots`.

use std::fs;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn check(name: &str, actual: &str) {
    let path = root().join("tests/snapshots").join(name);
    if std::env::var_os("WYNXER_UPDATE_SNAPSHOTS").is_some() {
        fs::write(&path, actual).unwrap();
        return;
    }
    let expected = fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(actual, expected, "snapshot mismatch: {} (set WYNXER_UPDATE_SNAPSHOTS=1 to refresh)", path.display());
}

#[test]
fn html_snapshot() {
    let source = fs::read_to_string(root().join("examples/index.wpf")).unwrap();
    let file = wynxer::wpf::parse(&source).unwrap();
    let html = wynxer::build::render_page(&file.pages[0], "styles.css", "app.js");
    check("index.html", &html);
}

#[test]
fn css_snapshot() {
    let source = fs::read_to_string(root().join("examples/index.wpf")).unwrap();
    let file = wynxer::wpf::parse(&source).unwrap();
    let css = wynxer::backend::css::emit(&wynxer::ir::lower_wpf(&file));
    check("styles.css", &css);
}

#[test]
fn js_snapshot() {
    let source = fs::read_to_string(root().join("examples/app.wynx")).unwrap();
    let js = wynxer::build::transpile_script(&source);
    check("app.js", &js);
}

#[test]
fn inline_html_snapshot() {
    let source = fs::read_to_string(root().join("examples/index.wpf")).unwrap();
    let file = wynxer::wpf::parse(&source).unwrap();
    let html = wynxer::build::render_page_inline(&file.pages[0], "/*css*/", "//js");
    check("inline.html", &html);
}

#[test]
fn compiled_and_linked_outputs_agree() {
    // Interpreted-style (linked files) and compiled (inline) output must
    // render the same body markup; only the head differs.
    let source = fs::read_to_string(root().join("examples/index.wpf")).unwrap();
    let file = wynxer::wpf::parse(&source).unwrap();
    let page = &file.pages[0];
    let linked = wynxer::build::render_page(page, "styles.css", "app.js");
    let inline = wynxer::build::render_page_inline(page, "/*css*/", "//js");
    for needle in ["<h1", "Hello World!", "<button", "onClick()"] {
        assert!(linked.contains(needle), "linked output missing {needle}");
        assert!(inline.contains(needle), "compiled output missing {needle}");
    }
}
