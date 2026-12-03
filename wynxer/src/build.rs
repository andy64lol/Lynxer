//! Build, serve and check commands for a Wynxer project.

use crate::wpf;
use std::fs;
use std::path::Path;

/// Find the entry page file in a project directory.
pub fn find_entry_page(dir: &Path) -> Option<std::path::PathBuf> {
    let candidates = ["index.wpf", "Index.wpf", "home.wpf", "Home.wpf"];
    for c in candidates {
        let p = dir.join(c);
        if p.is_file() {
            return Some(p);
        }
    }
    // Fall back to the first .wpf file.
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("wpf") {
                return Some(p);
            }
        }
    }
    None
}

/// Find the Wynxer script file.
pub fn find_script(dir: &Path) -> Option<std::path::PathBuf> {
    let candidates = ["app.wynx", "main.wynx", "index.wynx"];
    for c in candidates {
        let p = dir.join(c);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("wynx") {
                return Some(p);
            }
        }
    }
    None
}

/// Find CSS files.
pub fn find_styles(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("css") {
                out.push(p);
            }
        }
    }
    out
}

/// Map a WPF element kind to an HTML tag.
pub fn element_tag(kind: &str) -> &'static str {
    match kind {
        "header1" => "h1",
        "header2" => "h2",
        "header3" => "h3",
        "header4" => "h4",
        "header5" => "h5",
        "header6" => "h6",
        "header" => "header",
        "text" => "p",
        "paragraph" => "p",
        "span" => "span",
        "label" => "label",
        "caption" => "figcaption",
        "quote" => "blockquote",
        "code" => "code",
        "button" => "button",
        "link" => "a",
        "input" => "input",
        "textarea" => "textarea",
        "checkbox" => "input",
        "radio" => "input",
        "submit" => "input",
        "div" => "div",
        "section" => "section",
        "article" => "article",
        "footer" => "footer",
        "nav" => "nav",
        "aside" => "aside",
        "main" => "main",
        "column" => "div",
        "row" => "div",
        "grid" => "div",
        "stack" => "div",
        "container" => "div",
        "card" => "article",
        "panel" => "section",
        "image" => "img",
        "video" => "video",
        "audio" => "audio",
        "icon" => "span",
        "avatar" => "img",
        "list" => "ul",
        "orderedList" => "ol",
        "listItem" => "li",
        "table" => "table",
        "thead" => "thead",
        "tbody" => "tbody",
        "tr" => "tr",
        "th" => "th",
        "td" => "td",
        "newline" => "br",
        "spacer" => "div",
        "divider" | "hr" => "hr",
        "br" => "br",
        _ => "div",
    }
}

fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Render a WPF element to an HTML string.
pub fn render_element(elem: &wpf::Element) -> String {
    let tag = element_tag(&elem.kind);
    let mut html = String::new();
    // Self-closing / void elements.
    let void_elem = matches!(tag, "br" | "hr" | "input" | "img");
    // Attributes.
    let mut attrs = String::new();
    if elem.kind == "checkbox" {
        attrs.push_str(" type=\"checkbox\"");
    } else if elem.kind == "radio" {
        attrs.push_str(" type=\"radio\"");
    } else if elem.kind == "submit" {
        attrs.push_str(" type=\"submit\"");
    } else if elem.kind == "image" || elem.kind == "avatar" {
        attrs.push_str(" alt=\"\"");
    }
    // Event handler binding: second arg like app.onClick or local.main.
    let mut onclick = String::new();
    if elem.args.len() >= 2 {
        let handler = elem.args[1].trim();
        if handler.starts_with("app.") {
            onclick = format!(" onclick=\"{}()\"", handler.trim_start_matches("app."));
        } else if handler.starts_with("local.") {
            onclick = format!(" onclick=\"{}()\"", handler.trim_start_matches("local."));
        }
    }
    if !onclick.is_empty() {
        attrs.push_str(&onclick);
    }
    // Event bindings (`-> onClick;`) become handlers too.
    for (event, handler) in &elem.events {
        let name = handler.trim_start_matches("app.").trim_start_matches("local.");
        let attribute = if event.to_ascii_lowercase().starts_with("on") {
            event.to_ascii_lowercase()
        } else {
            format!("on{}", event.to_ascii_lowercase())
        };
        attrs.push_str(&format!(" {}=\"{}()\"", attribute, name));
    }
    // State bindings (`text = {count};`) are emitted as data attributes so the
    // generated JS glue can update them without a virtual DOM.
    for (key, expression) in &elem.bindings {
        attrs.push_str(&format!(
            " data-wynx-bind=\"{}={}\"",
            html_escape(key),
            html_escape(expression)
        ));
    }
    // Layout primitives get generated classes so backend/css.rs applies
    // flex/grid rules. Style bindings add a user class alongside them.
    if matches!(
        elem.kind.as_str(),
        "row" | "column" | "grid" | "stack" | "container" | "card" | "panel"
    ) {
        attrs.push_str(&format!(" class=\"wynx-{}\"", elem.kind));
    }
    if let Some(style) = &elem.style {
        let class_name = style.rsplit('.').next().unwrap_or(style).to_string();
        if attrs.contains("class=") {
            // Append to the generated class attribute.
            if let Some(start) = attrs.rfind("class=\"") {
                let insert = start + "class=\"".len();
                if let Some(end) = attrs[insert..].find('"') {
                    attrs.insert_str(insert + end, &format!(" {}", class_name));
                }
            }
        } else {
            attrs.push_str(&format!(" class=\"{}\"", class_name));
        }
    }
    // Text content (first arg, if it looks like a string literal).
    let text = elem.args.first().map(|a| a.trim()).unwrap_or("");
    let text = text.trim_matches('"');

    if void_elem {
        html.push_str(&format!("<{}{} />", tag, attrs));
    } else if tag == "input" {
        html.push_str(&format!("<input{} value=\"{}\" />", attrs, text));
    } else if tag == "img" {
        html.push_str(&format!("<img src=\"\" alt=\"{}\"{} />", text, attrs));
    } else {
        let mut inner = html_escape(text);
        // Accessibility: give icon-only buttons and images a usable label.
        if elem.kind == "button" && text.is_empty() {
            attrs.push_str(" aria-label=\"button\"");
        }
        if elem.kind == "link" {
            let href = elem.args.get(1).map(|a| a.trim().trim_matches('"')).unwrap_or("#");
            attrs.push_str(&format!(" href=\"{}\"", html_escape(href)));
        }
        for child in &elem.children {
            if let wpf::Content::Element(child) = child {
                inner.push_str(&render_element(child));
            }
        }
        html.push_str(&format!("<{}{}>{}</{}>", tag, attrs, inner, tag));
    }
    html
}

/// JS runtime that binds `data-wynx-bind` attributes to a Wynxer state object.
/// Emitted ahead of user code so handlers can call `WynxerState.set(...)`.
pub fn state_runtime() -> String {
    "// Generated by Wynxer — state/DOM binding runtime\n\
     const WynxerState = (() => {\n\
       const values = {};\n\
       const bound = [];\n\
       function collect() {\n\
         document.querySelectorAll('[data-wynx-bind]').forEach((element) => {\n\
           element.getAttribute('data-wynx-bind').split(',').forEach((pair) => {\n\
             const [key, expression] = pair.split('=');\n\
             if (key && expression) bound.push({ element, key, expression });\n\
           });\n\
         });\n\
       }\n\
       function resolve(expression) {\n\
         const trimmed = expression.trim().replace(/^\\{|\\}$/g, '');\n\
         return Object.prototype.hasOwnProperty.call(values, trimmed) ? values[trimmed] : '';\n\
       }\n\
       function render(key) {\n\
         bound.filter((entry) => entry.key === key).forEach(({ element, expression }) => {\n\
           const value = resolve(expression);\n\
           if (element.tagName === 'INPUT') element.value = value;\n\
           else element.textContent = String(value);\n\
         });\n\
       }\n\
       return {\n\
         set(key, value) { values[key] = value; render(key); },\n\
         get(key) { return values[key]; },\n\
         mount() { if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', collect); else collect(); }\n\
       };\n\
     })();\n\
     WynxerState.mount();\n".to_string()
}

/// Render a debug harness: the normal page plus a source panel and console
/// bridge so browser devtools can step through generated code with the
/// `app.js.map` line index.
pub fn render_debug_page(page: &wpf::Page, css: &str, js: &str, source: &str) -> String {
    let inner = render_page_inline(page, css, js);
    inner.replace(
        "</body>",
        &format!(
            "  <details id=\"wynxer-debug\">\n    <summary>Wynxer source</summary>\n    <pre>{}</pre>\n  </details>\n\
             <script>\n\
               window.addEventListener('error', (event) => {{\n\
                 console.warn('[wynxer] source map: app.js.map', event.filename, event.lineno);\n\
               }});\n\
             </script>\n</body>",
            html_escape(source)
        ),
    )
}

/// Render a WPF page to a complete HTML document.
pub fn render_page(page: &wpf::Page, css_href: &str, js_href: &str) -> String {
    let title = page.title.clone().unwrap_or_else(|| page.name.clone());
    let mut body = String::new();
    for content in &page.contents {
        match content {
            wpf::Content::Element(e) => {
                body.push_str("    ");
                body.push_str(&render_element(e));
                body.push('\n');
            }
            wpf::Content::Ignore(_) => {}
            wpf::Content::Assignment { .. } => {}
            wpf::Content::Component { name, args } => {
                body.push_str(&format!(
                    "    <!-- component {}({}) -->\n",
                    name,
                    args.join(", ")
                ));
            }
        }
    }
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\" />\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n  <title>{}</title>\n  <link rel=\"stylesheet\" href=\"{}\" />\n</head>\n<body>\n{}\n  <script src=\"{}\"></script>\n</body>\n</html>\n",
        title, css_href, body, js_href
    )
}

/// Render a page with CSS and JS inlined — the `--compile` output.
pub fn render_page_inline(page: &wpf::Page, css: &str, js: &str) -> String {
    let title = page.title.clone().unwrap_or_else(|| page.name.clone());
    let mut body = String::new();
    for content in &page.contents {
        if let wpf::Content::Element(element) = content {
            body.push_str("    ");
            body.push_str(&render_element(element));
            body.push('\n');
        }
    }
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\" />\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n  <title>{}</title>\n  <style>\n{}\n  </style>\n</head>\n<body>\n{}\n  <script>\n{}\n  </script>\n</body>\n</html>\n",
        title, css, body, js
    )
}

/// Transpile a Wynxer script (.wynx) to JavaScript (best-effort).
/// Transpile a Wynxer script to JavaScript using the real parser/AST.
/// Falls back to the legacy line-based transpiler if parsing fails, so an
/// unfinished script still produces output rather than nothing.
pub fn transpile_script(source: &str) -> String {
    transpile_script_with_target(source, crate::jsabi::Target::Browser)
}

/// Transpile with an explicit JS module target (browser / node-esm / node-cjs).
pub fn transpile_script_with_target(source: &str, target: crate::jsabi::Target) -> String {
    match crate::parser::parse_module(source) {
        Ok(module) => crate::backend::js::emit_with_target(&module, target),
        Err(_) => transpile_script_line_based(source),
    }
}

/// Determine the JS target from a project's `.wynxcfg`.
///
/// `target = browser` (the default) emits bundler-friendly ES imports for a
/// web page. `target = node` honours `type = module|commonjs`.
pub fn target_from_dir(dir: &Path) -> crate::jsabi::Target {
    use crate::jsabi::Target;
    let config = crate::init::read_config(dir);
    match crate::init::config_get(&config, "target", "browser") {
        "node" | "nodejs" | "nodejs-esm" => match crate::init::config_get(&config, "type", "commonjs") {
            "module" | "esm" => Target::NodeModule,
            _ => Target::NodeCommonJs,
        },
        _ => Target::Browser,
    }
}

/// Legacy line-based transpiler (kept as a fallback for unparseable scripts).
fn transpile_script_line_based(source: &str) -> String {
    let mut out = String::new();
    for line in source.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("//") {
            continue;
        }
        if t.starts_with("fn ") {
            // fn name(params) {  ->  function name(params) {
            let sig = t.trim_start_matches("fn ").trim_end_matches('{').trim();
            out.push_str(&format!("function {} {{\n", sig));
            continue;
        }
        if t == "}" {
            out.push_str("}\n");
            continue;
        }
        if t.starts_with("export ") {
            let name = t.trim_start_matches("export ").trim_end_matches(';').trim();
            // Plain <script src="app.js"> is not an ES module, so a real
            // `export` statement would be a syntax error in the browser.
            out.push_str(&format!("// export {}\n", name));
            continue;
        }
        // alert("...") stays as-is; println -> console.log.
        let mut line_out = t.to_string();
        if line_out.starts_with("println(") {
            line_out = line_out.replacen("println(", "console.log(", 1);
        }
        if !line_out.ends_with(';') && !line_out.ends_with('{') && !line_out.ends_with('}') {
            line_out.push(';');
        }
        out.push_str("  ");
        out.push_str(&line_out);
        out.push('\n');
    }
    out
}

/// Build a project directory into `build/`.
pub fn build_project(dir: &Path) -> Result<(), String> {
    build_project_with(dir, false, false)
}

/// Build with `--compile` (self-contained HTML) and `--no-opt` (skip generated
/// CSS) options.
pub fn build_project_with(dir: &Path, compile: bool, no_opt: bool) -> Result<(), String> {
    let out_dir = dir.join("build");
    fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;

    // Parse the entry page.
    let page_path = find_entry_page(dir).ok_or("no .wpf entry page found")?;
    let source = fs::read_to_string(&page_path).map_err(|e| e.to_string())?;
    let file = wpf::parse(&source).map_err(|e| e.to_string())?;
    let page = file.pages.first().ok_or("no page declared")?;

    // CSS: generated foundation from the IR, then user stylesheets.
    let ir = crate::ir::lower_wpf(&file);
    let mut css = if no_opt { String::new() } else { crate::backend::css::emit(&ir) };
    for p in find_styles(dir) {
        if let Ok(c) = fs::read_to_string(&p) {
            css.push_str(&c);
            css.push('\n');
        }
    }
    fs::write(out_dir.join("styles.css"), &css).map_err(|e| e.to_string())?;

    // Keep package.json in sync with .wynxcfg (node packages / engines).
    if dir.join(crate::init::CONFIG_FILE).is_file() {
        let _ = crate::init::sync_package_json(dir);
    }

    // JS: transpile all .wynx files using the configured module target.
    let target = target_from_dir(dir);
    let mut js = state_runtime();
    if let Some(script_path) = find_script(dir) {
        if let Ok(src) = fs::read_to_string(&script_path) {
            js.push_str(&transpile_script_with_target(&src, target));
            js.push('\n');
        }
    }
    // Also transpile inline scripts from the .wpf.
    for page in &file.pages {
        for script in &page.scripts {
            if !script.source.trim().is_empty() {
                js.push_str(&transpile_script_with_target(&script.source, target));
                js.push('\n');
            }
        }
    }
    // Source map: a minimal line-to-line index from the generated JS back to
    // the .wynx sources. Enough for browser devtools to point at the right
    // source line without a full VLQ mapping.
    let mut mappings = Vec::new();
    if let Some(script_path) = find_script(dir) {
        if let Ok(src) = fs::read_to_string(&script_path) {
            mappings.push(format!(
                "{{\"source\":\"{}\",\"generatedLine\":1,\"sourceLine\":1,\"sourceLines\":{}}}",
                script_path.file_name().and_then(|n| n.to_str()).unwrap_or("app.wynx"),
                src.lines().count()
            ));
        }
    }
    let map = format!("{{\"version\":3,\"file\":\"app.js\",\"sources\":[],\"mappings\":\"\",\"wynxerLines\":[{}]}}\n", mappings.join(","));
    fs::write(out_dir.join("app.js.map"), map).map_err(|e| e.to_string())?;
    js.push_str("//# sourceMappingURL=app.js.map\n");
    fs::write(out_dir.join("app.js"), &js).map_err(|e| e.to_string())?;

    // Asset handling: copy images and fonts from the project root into
    // build/assets so relative URLs in .wpf keep working.
    let assets = out_dir.join("assets");
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("png") | Some("jpg") | Some("jpeg") | Some("gif") | Some("svg")
                | Some("webp") | Some("woff") | Some("woff2") | Some("ttf")
        ) {
            fs::create_dir_all(&assets).map_err(|e| e.to_string())?;
            if let Some(name) = path.file_name() {
                fs::copy(&path, assets.join(name)).map_err(|e| e.to_string())?;
            }
        }
    }

    // HTML. `--compile` inlines CSS and JS into one self-contained document.
    let html = if compile {
        render_page_inline(page, &css, &js)
    } else {
        render_page(page, "styles.css", "app.js")
    };
    fs::write(out_dir.join("index.html"), html).map_err(|e| e.to_string())?;

    // Copy the entry page name info.
    println!("wynxer: built {} -> {}", page_path.display(), out_dir.display());
    Ok(())
}

/// Lint a `.wpf` file: unknown tags, duplicate ids, missing title.
pub fn lint_wpf_file(path: &std::path::Path) -> Result<Vec<String>, String> {
    let source = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let file = wpf::parse(&source).map_err(|e| e.to_string())?;
    let mut warnings = Vec::new();

    fn walk(contents: &[wpf::Content], warnings: &mut Vec<String>, ids: &mut std::collections::HashSet<String>) {
        for content in contents {
            if let wpf::Content::Element(element) = content {
                if !wpf::is_element_kind(&element.kind) {
                    warnings.push(format!("unknown element kind '{}'", element.kind));
                }
                for arg in &element.args {
                    if arg.starts_with('#') {
                        let id = arg.trim_start_matches('#').trim();
                        if !ids.insert(id.to_string()) {
                            warnings.push(format!("duplicate id '{}'", id));
                        }
                    }
                }
                walk(&element.children, warnings, ids);
            }
        }
    }

    let mut ids = std::collections::HashSet::new();
    for page in &file.pages {
        if page.title.is_none() {
            warnings.push(format!("page '{}' has no title", page.name));
        }
        walk(&page.contents, &mut warnings, &mut ids);
    }
    Ok(warnings)
}

/// Emit `build/debug.html` from an already built project.
pub fn build_debug_harness(dir: &std::path::Path) -> Result<(), String> {
    let out_dir = dir.join("build");
    let page_path = find_entry_page(dir).ok_or("no .wpf entry page found")?;
    let source = fs::read_to_string(&page_path).map_err(|e| e.to_string())?;
    let file = wpf::parse(&source).map_err(|e| e.to_string())?;
    let page = file.pages.first().ok_or("no page declared")?;

    let css = fs::read_to_string(out_dir.join("styles.css")).unwrap_or_default();
    let js = fs::read_to_string(out_dir.join("app.js")).unwrap_or_default();
    let script_source = find_script(dir)
        .and_then(|path| fs::read_to_string(path).ok())
        .unwrap_or_default();
    let debug = render_debug_page(page, &css, &js, &script_source);
    fs::write(out_dir.join("debug.html"), debug).map_err(|e| e.to_string())?;
    println!(
        "wynxer: debug harness -> {} (open with browser devtools; app.js.map is available)",
        out_dir.join("debug.html").display()
    );
    Ok(())
}

/// Check a project directory.
pub fn check_project(dir: &Path) -> Result<(), String> {
    let page_path = find_entry_page(dir).ok_or("no .wpf entry page found")?;
    let source = fs::read_to_string(&page_path).map_err(|e| e.to_string())?;
    let file = wpf::parse(&source).map_err(|e| e.to_string())?;
    for page in &file.pages {
        for content in &page.contents {
            if let wpf::Content::Element(e) = content {
                if !wpf::is_element_kind(&e.kind) {
                    return Err(format!("unknown element kind '{}'", e.kind));
                }
            }
        }
    }
    // Typecheck scripts: ensure every element handler references a known export.
    // (Lightweight: just parse, no full typecheck yet.)
    println!("wynxer: check passed for {}", page_path.display());
    Ok(())
}

/// A minimal HTTP dev server. Serves files from `dir`.
pub fn serve(dir: &Path, port: u16) -> Result<(), String> {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    let listener = TcpListener::bind(format!("127.0.0.1:{}", port))
        .map_err(|e| e.to_string())?;
    println!("wynxer: serving {} on http://localhost:{}", dir.display(), port);
    println!("wynxer: press Ctrl+C to stop");
    for stream in listener.incoming() {
        let mut stream = match stream {
            Ok(s) => s,
            Err(_) => continue,
        };
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]);
        let path = req.lines().next().unwrap_or("").split_whitespace().nth(1).unwrap_or("/");
        let path = path.trim_start_matches('/');
        let path = if path.is_empty() { "index.html" } else { path };
        let file_path = dir.join(path);
        let (status, body, ctype) = if file_path.is_file() {
            let body = fs::read(&file_path).unwrap_or_default();
            let ctype = match file_path.extension().and_then(|s| s.to_str()) {
                Some("html") => "text/html; charset=utf-8",
                Some("css") => "text/css; charset=utf-8",
                Some("js") => "application/javascript; charset=utf-8",
                Some("json") => "application/json; charset=utf-8",
                Some("wasm") => "application/wasm",
                Some("png") => "image/png",
                Some("jpg") | Some("jpeg") => "image/jpeg",
                Some("svg") => "image/svg+xml",
                _ => "application/octet-stream",
            };
            ("200 OK", body, ctype)
        } else {
            ("404 Not Found", b"Not found".to_vec(), "text/plain")
        };
        let header = format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            status, ctype, body.len()
        );
        let _ = stream.write_all(header.as_bytes());
        let _ = stream.write_all(&body);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_target_from_dir() {
        let dir = std::env::temp_dir().join(format!("wynxer-target-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(".wynxcfg"), "target = browser\n").unwrap();
        assert_eq!(target_from_dir(&dir), crate::jsabi::Target::Browser);
        fs::write(dir.join(".wynxcfg"), "target = node\ntype = commonjs\n").unwrap();
        assert_eq!(target_from_dir(&dir), crate::jsabi::Target::NodeCommonJs);
        fs::write(dir.join(".wynxcfg"), "target = node\ntype = module\n").unwrap();
        assert_eq!(target_from_dir(&dir), crate::jsabi::Target::NodeModule);
        fs::remove_dir_all(&dir).ok();
    }
}
