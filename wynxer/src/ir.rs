//! Intermediate representation for Wynxer pages, styles and logic.
//!
//! The IR is the single hand-off point between the front end (`.wpf` and
//! `.wynx`) and the HTML/CSS/JS backends. It is deliberately small: a page is
//! a tree of nodes with attributes, bindings and classes, and a module groups
//! pages with the logic and stylesheet sources they use.
//!
//! Components are expanded while lowering. A component usage
//! (`component card("Title");`) is replaced by the component's body with its
//! parameters substituted, so the HTML and CSS backends only ever see plain
//! element trees.

use std::collections::HashMap;

use crate::wpf::{self, ComponentDef, Content, WpfFile};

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
    /// The HTML tag this node renders as (`div`, `h1`, `img`, ...).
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

/// Maximum component nesting. Guards against a component that uses itself.
const MAX_COMPONENT_DEPTH: usize = 32;

/// Map a WPF element kind to its HTML tag. Shared by the HTML backend and the
/// lowering pass so the two cannot drift.
pub fn tag_for(kind: &str) -> String {
    match kind {
        "header1" => "h1",
        "header2" => "h2",
        "header3" => "h3",
        "header4" => "h4",
        "header5" => "h5",
        "header6" => "h6",
        "text" | "paragraph" => "p",
        "span" => "span",
        "label" => "label",
        "caption" => "figcaption",
        "quote" => "blockquote",
        "code" => "code",
        "button" => "button",
        "link" => "a",
        "input" | "checkbox" | "radio" | "submit" => "input",
        "textarea" => "textarea",
        "select" => "select",
        "option" => "option",
        "div" => "div",
        "section" => "section",
        "article" => "article",
        "header" => "header",
        "footer" => "footer",
        "nav" => "nav",
        "aside" => "aside",
        "main" => "main",
        "column" | "row" | "grid" | "stack" | "container" | "spacer" => "div",
        "card" => "article",
        "panel" => "section",
        "image" | "avatar" => "img",
        "video" => "video",
        "audio" => "audio",
        "icon" => "span",
        "list" => "ul",
        "orderedList" => "ol",
        "listItem" => "li",
        "table" => "table",
        "thead" => "thead",
        "tbody" => "tbody",
        "tr" => "tr",
        "th" => "th",
        "td" => "td",
        "newline" | "br" => "br",
        "divider" | "hr" => "hr",
        _ => "div",
    }
    .to_string()
}

/// Generated layout class for a WPF kind, if it has one.
pub fn layout_class(kind: &str) -> Option<&'static str> {
    match kind {
        "row" => Some("wynx-row"),
        "column" => Some("wynx-column"),
        "grid" => Some("wynx-grid"),
        "stack" => Some("wynx-stack"),
        "container" => Some("wynx-container"),
        "card" => Some("wynx-card"),
        "panel" => Some("wynx-panel"),
        "spacer" => Some("wynx-spacer"),
        _ => None,
    }
}

pub fn is_handler(value: &str) -> bool {
    let value = value.trim();
    value.starts_with("app.") || value.starts_with("local.")
}

fn handler_name(value: &str) -> String {
    value
        .trim()
        .trim_start_matches("app.")
        .trim_start_matches("local.")
        .to_string()
}

fn event_attribute(event: &str) -> String {
    let event = event.trim().to_ascii_lowercase();
    if event.starts_with("on") {
        event
    } else {
        format!("on{event}")
    }
}

fn literal(value: &str) -> String {
    value.trim().trim_matches('"').to_string()
}

/// Replace whole-word occurrences of `name` with `replacement`.
fn replace_word(input: &str, name: &str, replacement: &str) -> String {
    if name.is_empty() {
        return input.to_string();
    }
    let mut out = String::new();
    let mut rest = input;
    while let Some(index) = rest.find(name) {
        let before = rest[..index].chars().next_back();
        let after = rest[index + name.len()..].chars().next();
        let boundary_before = before
            .map(|c| !c.is_alphanumeric() && c != '_')
            .unwrap_or(true);
        let boundary_after = after
            .map(|c| !c.is_alphanumeric() && c != '_')
            .unwrap_or(true);
        if boundary_before && boundary_after {
            out.push_str(&rest[..index]);
            out.push_str(replacement);
        } else {
            out.push_str(&rest[..index + name.len()]);
        }
        rest = &rest[index + name.len()..];
    }
    out.push_str(rest);
    out
}

fn substitute(value: &str, scope: &HashMap<String, String>) -> String {
    let trimmed = value.trim();
    if let Some(replacement) = scope.get(trimmed) {
        return replacement.clone();
    }
    let mut out = value.to_string();
    for (name, replacement) in scope {
        out = replace_word(&out, name, replacement.trim().trim_matches('"'));
    }
    out
}

fn lower_contents(
    contents: &[Content],
    components: &[ComponentDef],
    scope: &HashMap<String, String>,
    depth: usize,
) -> Vec<IrNode> {
    let mut nodes = Vec::new();
    for content in contents {
        match content {
            Content::Element(element) => {
                nodes.push(lower_element_inner(element, components, scope, depth));
            }
            Content::Component { name, args } => {
                if depth >= MAX_COMPONENT_DEPTH {
                    continue;
                }
                let Some(definition) = components.iter().find(|c| &c.name == name) else {
                    // `check` and `lint` report unresolved components; the
                    // renderer stays silent rather than emitting a comment.
                    continue;
                };
                let mut child_scope = HashMap::new();
                for (param, value) in definition.params.iter().zip(args) {
                    child_scope.insert(param.clone(), substitute(value, scope));
                }
                nodes.extend(lower_contents(
                    &definition.body,
                    components,
                    &child_scope,
                    depth + 1,
                ));
            }
            Content::Ignore(_) | Content::Assignment { .. } => {}
        }
    }
    nodes
}

/// Lower a single WPF element (public for the build helpers and tests).
pub fn lower_element(element: &wpf::Element, components: &[ComponentDef]) -> IrNode {
    lower_element_inner(element, components, &HashMap::new(), 0)
}

fn lower_element_inner(
    element: &wpf::Element,
    components: &[ComponentDef],
    scope: &HashMap<String, String>,
    depth: usize,
) -> IrNode {
    let tag = tag_for(&element.kind);
    let args: Vec<String> = element
        .args
        .iter()
        .map(|value| substitute(value, scope))
        .collect();

    let mut attributes = Vec::new();
    let mut push = |name: &str, value: String| {
        attributes.push(IrAttribute {
            name: name.to_string(),
            value,
        });
    };

    match element.kind.as_str() {
        "checkbox" | "radio" | "submit" => push("type", element.kind.clone()),
        "image" | "avatar" => {
            push(
                "src",
                literal(args.first().map(String::as_str).unwrap_or("")),
            );
            push(
                "alt",
                literal(args.get(1).map(String::as_str).unwrap_or("")),
            );
        }
        "video" | "audio" => {
            push(
                "src",
                literal(args.first().map(String::as_str).unwrap_or("")),
            );
        }
        "input" => {
            push(
                "value",
                literal(args.first().map(String::as_str).unwrap_or("")),
            );
        }
        "link" => {
            let href = args
                .get(1)
                .filter(|value| !is_handler(value))
                .map(|value| literal(value))
                .unwrap_or_else(|| "#".to_string());
            push("href", href);
        }
        "button" => {
            if let Some(value) = args.get(1).filter(|value| is_handler(value)) {
                push("onclick", format!("{}()", handler_name(value)));
            }
        }
        _ => {}
    }

    for (event, handler) in &element.events {
        push(
            &event_attribute(event),
            format!("{}()", handler_name(&substitute(handler, scope))),
        );
    }

    let bindings = element
        .bindings
        .iter()
        .map(|(key, expression)| IrBinding {
            // Binding keys are attribute names (`text`, `value`, ...), never
            // component parameters, so only the expression is substituted.
            key: key.clone(),
            expression: substitute(expression, scope),
        })
        .collect();

    let mut classes = Vec::new();
    if let Some(class) = layout_class(&element.kind) {
        classes.push(class.to_string());
    }
    if let Some(style) = &element.style {
        let class = substitute(style, scope);
        classes.push(class.rsplit('.').next().unwrap_or(&class).to_string());
    }

    let text = if matches!(
        element.kind.as_str(),
        "image"
            | "avatar"
            | "video"
            | "audio"
            | "input"
            | "checkbox"
            | "radio"
            | "submit"
            | "newline"
            | "br"
            | "divider"
            | "hr"
    ) {
        String::new()
    } else {
        literal(args.first().map(String::as_str).unwrap_or(""))
    };

    IrNode {
        tag,
        text,
        attributes,
        bindings,
        classes,
        children: lower_contents(&element.children, components, scope, depth),
    }
}

/// Lower one page, expanding any components from `components`.
pub fn lower_page(page: &wpf::Page, components: &[ComponentDef]) -> IrPage {
    let mut all: Vec<ComponentDef> = components.to_vec();
    all.extend(page.components.iter().cloned());
    IrPage {
        name: page.name.clone(),
        title: page.title.clone().unwrap_or_else(|| page.name.clone()),
        root: lower_contents(&page.contents, &all, &HashMap::new(), 0),
    }
}

/// Lower a parsed WPF file into the IR.
pub fn lower_wpf(file: &WpfFile) -> IrModule {
    let mut module = IrModule {
        name: file
            .pages
            .first()
            .map(|page| page.name.clone())
            .unwrap_or_default(),
        ..Default::default()
    };
    for import in &file.imports {
        match import.kind {
            wpf::ImportKind::Script => module.scripts.push(import.name.clone()),
            wpf::ImportKind::Styles => module.stylesheets.push(import.name.clone()),
        }
    }
    for page in &file.pages {
        module.pages.push(lower_page(page, &file.components));
    }
    module
}

/// Component usages that have no definition, in source order.
pub fn unknown_components(file: &WpfFile) -> Vec<String> {
    let mut defined: Vec<&str> = file.components.iter().map(|c| c.name.as_str()).collect();
    for page in &file.pages {
        defined.extend(page.components.iter().map(|c| c.name.as_str()));
    }
    let mut unknown = Vec::new();
    for page in &file.pages {
        collect_unknown(&page.contents, &defined, &mut unknown);
    }
    unknown
}

fn collect_unknown(contents: &[Content], defined: &[&str], out: &mut Vec<String>) {
    for content in contents {
        match content {
            Content::Element(element) => collect_unknown(&element.children, defined, out),
            Content::Component { name, .. }
                if !defined.contains(&name.as_str()) && !out.contains(name) =>
            {
                out.push(name.clone());
            }
            _ => {}
        }
    }
}

/// Component usages that pass the wrong number of arguments.
pub fn component_arity_errors(file: &WpfFile) -> Vec<String> {
    let mut definitions: Vec<&ComponentDef> = file.components.iter().collect();
    for page in &file.pages {
        definitions.extend(page.components.iter());
    }
    let mut errors = Vec::new();
    for page in &file.pages {
        collect_arity(&page.contents, &definitions, &mut errors);
    }
    errors
}

fn collect_arity(contents: &[Content], definitions: &[&ComponentDef], out: &mut Vec<String>) {
    for content in contents {
        match content {
            Content::Element(element) => collect_arity(&element.children, definitions, out),
            Content::Component { name, args } => {
                if let Some(definition) = definitions.iter().find(|c| &c.name == name) {
                    if definition.params.len() != args.len() {
                        out.push(format!(
                            "component '{}' expects {} argument(s), got {}",
                            name,
                            definition.params.len(),
                            args.len()
                        ));
                    }
                }
            }
            _ => {}
        }
    }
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
        assert_eq!(row.tag, "div");
        assert_eq!(row.classes, vec!["wynx-row"]);
        assert_eq!(row.children[0].tag, "p");
        assert_eq!(row.children[0].text, "hi");
        assert_eq!(row.children[0].bindings[0].expression, "{count}");
    }

    #[test]
    fn expands_components_and_substitutes_parameters() {
        let source = r#"component card(title) {
  element.card {
    element.header3(title);
    element.text("Read more");
  }
}
page index {
  contents {
    component card("Hello");
  }
}
"#;
        let file = wpf::parse(source).unwrap();
        let ir = lower_wpf(&file);
        let card = &ir.pages[0].root[0];
        assert_eq!(card.classes, vec!["wynx-card"]);
        assert_eq!(card.children[0].text, "Hello");
        assert_eq!(card.children[1].text, "Read more");
        assert!(unknown_components(&file).is_empty());
    }

    #[test]
    fn reports_unknown_components_and_arity() {
        let source = "page index {\n contents {\n  component missing(\"x\");\n }\n}\n";
        let file = wpf::parse(source).unwrap();
        assert_eq!(unknown_components(&file), vec!["missing".to_string()]);

        let source = "component one(a) {\n element.text(a);\n}\npage index {\n contents {\n  component one();\n }\n}\n";
        let file = wpf::parse(source).unwrap();
        assert_eq!(component_arity_errors(&file).len(), 1);
    }

    #[test]
    fn image_gets_a_src_and_alt() {
        let node = lower_element(
            &wpf::Element {
                kind: "image".into(),
                args: vec!["photo.png".into(), "\"A photo\"".into()],
                ..Default::default()
            },
            &[],
        );
        assert_eq!(node.tag, "img");
        assert_eq!(node.attributes[0].name, "src");
        assert_eq!(node.attributes[0].value, "photo.png");
        assert_eq!(node.attributes[1].name, "alt");
        assert_eq!(node.attributes[1].value, "A photo");
    }
}
