//! Port of `lynxer/formatter.cpp`.
//!
//! Reformats source without changing its tokens: canonical spacing, four-space
//! indentation and preserved comments. `--format-oneline` collapses the file
//! onto one physical line and turns `//` comments into the delimited form the
//! language provides.

use lynxer_lexer::{Lexer, Token, TokenKind};

use crate::error::Diagnostic;
use crate::parser::Parser;

fn is_word(token: &Token) -> bool {
    matches!(
        token.kind,
        TokenKind::Identifier
            | TokenKind::Number
            | TokenKind::String
            | TokenKind::Char
            | TokenKind::InterpString
    )
}

fn is_symbol(token: &Token, text: &str) -> bool {
    token.kind == TokenKind::Symbol && token.text == text
}

/// Any symbol that is not pure punctuation (a brace, bracket, comma, semicolon
/// or member dot) reads as an operator for spacing purposes.
fn is_operator(token: &Token) -> bool {
    token.kind == TokenKind::Symbol
        && !matches!(
            token.text.as_str(),
            "," | ";" | "(" | ")" | "[" | "]" | "{" | "}" | "."
        )
}

fn ends_with(text: &str, suffix: &str) -> bool {
    text.ends_with(suffix)
}

fn trim_copy(text: &str) -> &str {
    text.trim()
}

/// Trailing whitespace only, so indentation survives.
fn rstrip_copy(text: &str) -> &str {
    text.trim_end_matches([' ', '\t', '\r'])
}

fn needs_space(previous: Option<&Token>, current: &Token) -> bool {
    let Some(previous) = previous else {
        return false;
    };
    if [";", ")", "]", "}", ".", ","]
        .iter()
        .any(|text| is_symbol(current, text))
    {
        return false;
    }
    if ["(", "[", "."].iter().any(|text| is_symbol(previous, text)) {
        return false;
    }
    if is_symbol(current, "(") {
        return false;
    }
    if ["+", "-", "~", "!"]
        .iter()
        .any(|text| is_symbol(current, text))
    {
        return is_word(previous) || is_symbol(previous, ")") || is_symbol(previous, "]");
    }
    if ["+", "-", "~", "!"]
        .iter()
        .any(|text| is_symbol(previous, text))
    {
        return is_word(current) || is_symbol(current, "(") || is_symbol(current, "[");
    }
    if is_operator(previous) || is_operator(current) {
        return true;
    }
    if is_word(previous) && is_word(current) {
        return true;
    }
    if (is_symbol(previous, ")") || is_symbol(previous, "]") || is_symbol(previous, "}"))
        && is_word(current)
    {
        return true;
    }
    false
}

/// Comment text found between two tokens. A `//` line is kept as written; a
/// `///`/`////` block is kept verbatim, including its delimiters.
fn comments_in_gap(gap: &str) -> Vec<String> {
    let mut comments = Vec::new();
    let lines: Vec<&str> = gap.split('\n').collect();
    let mut index = 0;
    while index < lines.len() {
        let stripped = trim_copy(lines[index]);
        if stripped.is_empty() {
            index += 1;
            continue;
        }
        let delimiter = if stripped.starts_with("////") {
            "////"
        } else if stripped.starts_with("///") {
            "///"
        } else {
            ""
        };
        if !delimiter.is_empty() {
            if stripped.len() > delimiter.len() && ends_with(stripped, delimiter) {
                comments.push(stripped.to_string());
                index += 1;
                continue;
            }
            let mut block = stripped.to_string();
            while index + 1 < lines.len() {
                index += 1;
                block.push('\n');
                block.push_str(trim_copy(lines[index]));
                if ends_with(trim_copy(lines[index]), delimiter) {
                    break;
                }
            }
            comments.push(block);
            index += 1;
            continue;
        }
        if stripped.starts_with("//") {
            comments.push(stripped.to_string());
        }
        index += 1;
    }
    comments
}

fn oneline_comment(comment: &str) -> String {
    let collapsed: String = comment
        .chars()
        .map(|character| match character {
            '\n' | '\r' => ' ',
            other => other,
        })
        .collect();
    if collapsed.starts_with("///") {
        return collapsed;
    }
    // `// text` cannot survive on one line next to code, so use the delimited
    // form the language provides.
    format!("///{} ///", &collapsed[2..])
}

struct Writer {
    oneline: bool,
    indent: i32,
    lines: Vec<String>,
}

impl Writer {
    fn new(oneline: bool) -> Self {
        Self {
            oneline,
            indent: 0,
            lines: vec![String::new()],
        }
    }

    fn current_blank(&self) -> bool {
        trim_copy(self.lines.last().map(String::as_str).unwrap_or("")).is_empty()
    }

    fn append(&mut self, text: &str, space: bool) {
        if text.is_empty() {
            return;
        }
        let line = self.lines.last_mut().expect("writer has a line");
        if space && !line.is_empty() && !line.ends_with(' ') {
            line.push(' ');
        }
        line.push_str(text);
    }

    fn newline(&mut self, force: bool) {
        if self.oneline {
            let line = self.lines.last_mut().expect("writer has a line");
            if !line.is_empty() && !line.ends_with(' ') {
                line.push(' ');
            }
            return;
        }
        if force || !self.current_blank() {
            self.lines.push(" ".repeat(4 * self.indent.max(0) as usize));
        }
    }

    fn align_current_indent(&mut self) {
        if self.oneline {
            return;
        }
        if self.current_blank() {
            if let Some(line) = self.lines.last_mut() {
                *line = " ".repeat(4 * self.indent.max(0) as usize);
            }
        }
    }

    fn finish(&self) -> String {
        if self.oneline {
            let mut collapsed = String::new();
            let mut pending_space = false;
            for character in self.lines.last().map(String::as_str).unwrap_or("").chars() {
                if character.is_ascii_whitespace() {
                    pending_space = !collapsed.is_empty();
                    continue;
                }
                if pending_space {
                    collapsed.push(' ');
                    pending_space = false;
                }
                collapsed.push(character);
            }
            return collapsed;
        }
        let mut result: Vec<&str> = self.lines.iter().map(String::as_str).collect();
        while result.last().is_some_and(|line| trim_copy(line).is_empty()) {
            result.pop();
        }
        let output = result
            .iter()
            .map(|line| rstrip_copy(line))
            .collect::<Vec<_>>()
            .join("\n");
        format!("{}\n", trim_copy(&output))
    }
}

fn emit_comments(writer: &mut Writer, gap: &str, oneline: bool) {
    for comment in comments_in_gap(gap) {
        if oneline {
            let blank = writer.current_blank();
            writer.append(&oneline_comment(&comment), !blank);
            writer.append(" ", false);
        } else {
            writer.newline(false);
            writer.append(&comment, false);
            writer.newline(false);
        }
    }
}

/// Format `source`, returning an error when it does not lex or parse.
pub fn format_source(source: &str, display: &str, oneline: bool) -> Result<String, Diagnostic> {
    let tokens = Lexer::new(source)
        .scan()
        .map_err(|error| Diagnostic::new(error.message, error.line, error.column))?;
    // Tooling parse: entry points are optional and deprecation warnings belong
    // to execution/lint, not to a mechanical rewrite.
    Parser::new(tokens.clone())
        .with_source_path(std::path::Path::new(display))
        .parse_library()
        .map_err(|error| error)?;

    let mut writer = Writer::new(oneline);
    let mut previous: Option<&Token> = None;
    let mut previous_end = 0usize;
    let mut paren_depth = 0i32;

    for (index, token) in tokens.iter().enumerate() {
        if token.kind == TokenKind::End {
            break;
        }
        let next = tokens.get(index + 1);

        let gap = &source[previous_end..token.start];
        emit_comments(&mut writer, gap, oneline);

        let raw = &source[token.start..token.end];
        if is_symbol(token, "{") {
            let blank = writer.current_blank();
            writer.append("{", !blank);
            writer.indent += 1;
            writer.newline(false);
        } else if is_symbol(token, "}") {
            if writer.indent > 0 {
                writer.indent -= 1;
            }
            writer.newline(false);
            writer.align_current_indent();
            writer.append("}", false);
            let continues = next.is_some_and(|next| {
                [";", ",", ")", "]"]
                    .iter()
                    .any(|text| is_symbol(next, text))
            });
            let keyword_follows = next.is_some_and(|next| {
                next.kind == TokenKind::Identifier
                    && matches!(next.text.as_str(), "else" | "elif" | "catch")
            });
            if !continues && !keyword_follows {
                writer.newline(false);
            }
        } else if is_symbol(token, ";") {
            writer.append(";", false);
            if paren_depth > 0 {
                writer.append(" ", false);
            } else {
                writer.newline(false);
            }
        } else if is_symbol(token, ",") {
            writer.append(",", false);
            writer.append(" ", false);
        } else {
            writer.append(raw, needs_space(previous, token));
        }

        if is_symbol(token, "(") {
            paren_depth += 1;
        } else if is_symbol(token, ")") && paren_depth > 0 {
            paren_depth -= 1;
        }
        previous = Some(token);
        previous_end = token.end;
    }

    emit_comments(&mut writer, &source[previous_end..], oneline);
    Ok(writer.finish())
}
