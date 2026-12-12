//! HTML backend: renders the IR as semantic HTML.
//!
//! All page markup flows through this module. The build pipeline lowers
//! `.wpf` to [`crate::ir::IrModule`] (expanding components) and then asks this
//! backend for the final document, so there is exactly one HTML emitter.

use crate::ir::{IrNode, IrPage};

/// HTML elements that cannot have children.
const VOID_TAGS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

pub fn escape_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn escape_attribute(value: &str) -> String {
    escape_text(value).replace('"', "&quot;")
}

/// Render one IR node (and its descendants) to an HTML fragment.
pub fn render_node(node: &IrNode) -> String {
    let mut attrs = String::new();
    for attribute in &node.attributes {
        attrs.push_str(&format!(
            " {}=\"{}\"",
            attribute.name,
            escape_attribute(&attribute.value)
        ));
    }
    if !node.bindings.is_empty() {
        let bindings = node
            .bindings
            .iter()
            .map(|binding| format!("{}={}", binding.key, binding.expression))
            .collect::<Vec<_>>()
            .join(",");
        attrs.push_str(&format!(
            " data-wynx-bind=\"{}\"",
            escape_attribute(&bindings)
        ));
    }
    if !node.classes.is_empty() {
        attrs.push_str(&format!(
            " class=\"{}\"",
            escape_attribute(&node.classes.join(" "))
        ));
    }
    if node.tag == "button" && node.text.is_empty() && !attrs.contains("aria-label") {
        attrs.push_str(" aria-label=\"button\"");
    }

    if VOID_TAGS.contains(&node.tag.as_str()) {
        return format!("<{}{} />", node.tag, attrs);
    }

    let mut inner = escape_text(&node.text);
    for child in &node.children {
        inner.push_str(&render_node(child));
    }
    format!("<{}{}>{}</{}>", node.tag, attrs, inner, node.tag)
}

fn render_body(page: &IrPage) -> String {
    let mut body = String::new();
    for node in &page.root {
        body.push_str("    ");
        body.push_str(&render_node(node));
        body.push('\n');
    }
    body
}

fn head(title: &str) -> String {
    format!(
        "  <meta charset=\"utf-8\" />\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n  <title>{}</title>\n",
        escape_text(title)
    )
}

/// Render a page linked to external CSS and JS files.
pub fn render_page(page: &IrPage, css_href: &str, js_href: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n{}  <link rel=\"stylesheet\" href=\"{}\" />\n</head>\n<body>\n{}\n  <script src=\"{}\"></script>\n</body>\n</html>\n",
        head(&page.title),
        escape_attribute(css_href),
        render_body(page),
        escape_attribute(js_href)
    )
}

/// Render a self-contained page with CSS and JS inlined.
pub fn render_page_inline(page: &IrPage, css: &str, js: &str) -> String {
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n{}  <style>\n{}\n  </style>\n</head>\n<body>\n{}\n  <script>\n{}\n  </script>\n</body>\n</html>\n",
        head(&page.title),
        css,
        render_body(page),
        js
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{IrAttribute, IrBinding};

    fn page_with(nodes: Vec<IrNode>) -> IrPage {
        IrPage {
            name: "index".into(),
            title: "Home".into(),
            root: nodes,
        }
    }

    #[test]
    fn renders_nested_markup_and_bindings() {
        let node = IrNode {
            tag: "div".into(),
            text: String::new(),
            attributes: Vec::new(),
            bindings: vec![
                IrBinding {
                    key: "text".into(),
                    expression: "{count}".into(),
                },
                IrBinding {
                    key: "value".into(),
                    expression: "{name}".into(),
                },
            ],
            classes: vec!["wynx-row".into(), "blue-text".into()],
            children: vec![IrNode {
                tag: "p".into(),
                text: "Hello & <world>".into(),
                attributes: Vec::new(),
                bindings: Vec::new(),
                classes: Vec::new(),
                children: Vec::new(),
            }],
        };
        let html = render_node(&node);
        assert_eq!(
            html,
            "<div data-wynx-bind=\"text={count},value={name}\" class=\"wynx-row blue-text\"><p>Hello &amp; &lt;world&gt;</p></div>"
        );
    }

    #[test]
    fn renders_images_with_src_and_alt() {
        let node = IrNode {
            tag: "img".into(),
            text: String::new(),
            attributes: vec![
                IrAttribute {
                    name: "src".into(),
                    value: "photo.png".into(),
                },
                IrAttribute {
                    name: "alt".into(),
                    value: "A photo".into(),
                },
            ],
            bindings: Vec::new(),
            classes: Vec::new(),
            children: Vec::new(),
        };
        assert_eq!(
            render_node(&node),
            "<img src=\"photo.png\" alt=\"A photo\" />"
        );
    }

    #[test]
    fn linked_and_inline_pages_share_the_body() {
        let page = page_with(vec![IrNode {
            tag: "h1".into(),
            text: "Hi".into(),
            attributes: Vec::new(),
            bindings: Vec::new(),
            classes: Vec::new(),
            children: Vec::new(),
        }]);
        let linked = render_page(&page, "styles.css", "app.js");
        let inline = render_page_inline(&page, "/*css*/", "//js");
        assert!(linked.contains("    <h1>Hi</h1>\n"));
        assert!(inline.contains("    <h1>Hi</h1>\n"));
        assert!(linked.contains("<link rel=\"stylesheet\" href=\"styles.css\" />"));
    }
}
