//! Intermediate representation for Wynxer pages, styles and logic.
//!
//! The IR is the single hand-off point between the front end (`.wpf` and
//! `.wynx`) and the HTML/CSS/JS backends. It is deliberately small: a page is
//! a tree of nodes with attributes, bindings and a class, and a module groups
//! pages with the logic and stylesheet sources they use.

use crate::wpf::{self, Content, WpfFile};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrAttribute {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrBinding {
    pub key: String,
    pub expression: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrNode {
    pub tag: String,
    pub text: String,
    pub attributes: Vec<IrAttribute>,
    pub bindings: Vec<IrBinding>,
    pub classes: Vec<String>,
    pub children: Vec<IrNode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrPage {
    pub name: String,
    pub title: String,
    pub root: Vec<IrNode>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IrModule {
    pub name: String,
    pub pages: Vec<IrPage>,
    pub scripts: Vec<String>,
    pub stylesheets: Vec<String>,
}

/// Map a WPF element kind to its HTML tag. Shared with the HTML backend so
/// the two cannot drift.
pub fn tag_for(kind: &str) -> String {
    match kind {
        "header1" => "h1".to_string(),
        "header2" => "h2".to_string(),
        "header3" => "h3".to_string(),
        "header4" => "h4".to_string(),
        "header5" => "h5".to_string(),
        "header6" => "h6".to_string(),
        "text" | "paragraph" => "p".to_string(),
        "caption" => "figcaption".to_string(),
        "quote" => "blockquote".to_string(),
        "code" => "code".to_string(),
        "link" => "a".to_string(),
        "textarea" => "textarea".to_string(),
        "checkbox" | "radio" | "submit" | "input" => "input".to_string(),
        "image" | "avatar" => "img".to_string(),
        "list" => "ul".to_string(),
        "orderedList" => "ol".to_string(),
        "listItem" => "li".to_string(),
        "table" => "table".to_string(),
        "thead" => "thead".to_string(),
        "tbody" => "tbody".to_string(),
        "tr" => "tr".to_string(),
        "th" => "th".to_string(),
        "td" => "td".to_string(),
        "newline" | "br" => "br".to_string(),
        "divider" | "hr" => "hr".to_string(),
        _ => kind.to_string(),
    }
}

fn lower_element(element: &wpf::Element) -> IrNode {
    let tag = tag_for(&element.kind);
    let text = element
        .args
        .first()
        .map(|value| value.trim().trim_matches('"').to_string())
        .unwrap_or_default();

    let mut attributes = Vec::new();
    if matches!(element.kind.as_str(), "checkbox" | "radio" | "submit") {
        attributes.push(IrAttribute {
            name: "type".into(),
            value: element.kind.clone(),
        });
    }
    if matches!(element.kind.as_str(), "image" | "avatar") {
        attributes.push(IrAttribute {
            name: "alt".into(),
            value: text.clone(),
        });
    }
    for (event, handler) in &element.events {
        let name = handler.trim_start_matches("app.").trim_start_matches("local.");
        let attribute = if event.to_ascii_lowercase().starts_with("on") {
            event.to_ascii_lowercase()
        } else {
            format!("on{}", event.to_ascii_lowercase())
        };
        attributes.push(IrAttribute {
            name: attribute,
            value: format!("{name}()"),
        });
    }

    let bindings = element
        .bindings
        .iter()
        .map(|(key, expression)| IrBinding {
            key: key.clone(),
            expression: expression.clone(),
        })
        .collect();
    let classes = element
        .style
        .as_ref()
        .map(|style| vec![style.rsplit('.').next().unwrap_or(style).to_string()])
        .unwrap_or_default();
    let children = element
        .children
        .iter()
        .filter_map(|content| match content {
            Content::Element(child) => Some(lower_element(child)),
            _ => None,
        })
        .collect();

    IrNode {
        tag,
        text,
        attributes,
        bindings,
        classes,
        children,
    }
}

/// Lower a parsed WPF file into the IR.
pub fn lower_wpf(file: &WpfFile) -> IrModule {
    let mut module = IrModule::default();
    for import in &file.imports {
        match import.kind {
            wpf::ImportKind::Script => module.scripts.push(import.name.clone()),
            wpf::ImportKind::Styles => module.stylesheets.push(import.name.clone()),
        }
    }
    for page in &file.pages {
        let root = page
            .contents
            .iter()
            .filter_map(|content| match content {
                Content::Element(element) => Some(lower_element(element)),
                _ => None,
            })
            .collect();
        module.pages.push(IrPage {
            name: page.name.clone(),
            title: page.title.clone().unwrap_or_else(|| page.name.clone()),
            root,
        });
    }
    module
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowers_nested_element_with_binding() {
        let source = "page index {\n contents {\n  element.row {\n   element.text(\"hi\");\n   text = {count};\n  }\n }\n}\n";
        let file = wpf::parse(source).unwrap();
        let ir = lower_wpf(&file);
        assert_eq!(ir.pages.len(), 1);
        let row = &ir.pages[0].root[0];
        assert_eq!(row.tag, "row");
        assert_eq!(row.children[0].tag, "p");
        assert_eq!(row.children[0].text, "hi");
        assert_eq!(row.children[0].bindings[0].expression, "{count}");
    }
}
