use std::process::ExitCode;

use lynxer_config::Config;
use lynxer_lexer::{Lexer, TokenKind};
use lynxer_rust::{
    execute_program_from, parse_source_from, parse_source_with_warnings, render_error,
    render_warning,
};
use lynxer_rust::{formatter, lint, validate};

fn repl(config: &Config) -> i32 {
    use std::io::Write;
    println!(
        "{}",
        config.get("repl.banner", "Lynxer Rust REPL (type :quit to exit)")
    );
    let mut buffer = String::new();
    loop {
        print!("lynxer> ");
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).is_err() {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == ":quit" || trimmed == ":exit" {
            break;
        }
        if trimmed == ":help" {
            println!("{}", config.get("repl.help", "Commands: :quit, :help"));
            continue;
        }
        buffer.push_str(&line);
        let source = format!("fn setup(){{}}\nfn main(){{\n{buffer}\n}}\n");
        match parse_source_from(&source, std::path::Path::new("<repl>")) {
            Ok(report) => {
                if let Err(error) = execute_program_from(&report.program, std::path::Path::new("."))
                {
                    if let Some(code) = requested_exit(&error) {
                        return code;
                    }
                    eprintln!("{}", render_error("<repl>", &source, &error));
                }
                buffer.clear();
            }
            Err(error) => {
                // If it looks incomplete, keep buffering.
                let msg = error.message.to_lowercase();
                if msg.contains("expected") || msg.contains("end of file") {
                    continue;
                }
                eprintln!("{}", render_error("<repl>", &source, &error));
                buffer.clear();
            }
        }
    }
    println!();
    0
}

fn json_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn lsp_read_message() -> Option<String> {
    use std::io::Read;
    let _header = String::new();
    let stdin = std::io::stdin();
    let mut stdin = stdin.lock();
    let mut byte = [0u8; 1];
    let mut buf = Vec::new();
    // read headers
    loop {
        if stdin.read(&mut byte).ok()? == 0 {
            return None;
        }
        buf.push(byte[0]);
        if buf.ends_with(b"\r\n\r\n") {
            break;
        }
        if buf.len() > 8192 {
            return None;
        }
    }
    let headers = String::from_utf8_lossy(&buf).to_string();
    let mut content_length: usize = 0;
    for line in headers.lines() {
        let lower = line.to_ascii_lowercase();
        if let Some(v) = lower.strip_prefix("content-length:") {
            content_length = v.trim().parse().unwrap_or(0);
        }
    }
    if content_length == 0 {
        return None;
    }
    let mut body = vec![0u8; content_length];
    stdin.read_exact(&mut body).ok()?;
    String::from_utf8(body).ok()
}

fn lsp_send(msg: &str) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = write!(out, "Content-Length: {}\r\n\r\n{}", msg.len(), msg);
    let _ = out.flush();
}

fn lsp_json_get_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\"", key);
    let pos = json.find(&needle)?;
    let rest = &json[pos + needle.len()..];
    let colon = rest.find(':')?;
    let rest = rest[colon + 1..].trim_start();
    if !rest.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut chars = rest[1..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    if let Ok(v) = u16::from_str_radix(&hex, 16) {
                        if let Some(ch) = char::from_u32(v as u32) {
                            out.push(ch);
                        }
                    }
                }
                other => out.push(other),
            },
            _ => out.push(c),
        }
    }
    None
}

fn lsp_json_get_int(json: &str, key: &str) -> Option<i64> {
    let needle = format!("\"{}\"", key);
    let pos = json.find(&needle)?;
    let rest = &json[pos + needle.len()..];
    let colon = rest.find(':')?;
    let rest = rest[colon + 1..].trim_start();
    let num: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    num.parse().ok()
}

fn lsp_json_array(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\"", key);
    let pos = json.find(&needle)?;
    let rest = &json[pos + needle.len()..];
    let colon = rest.find(':')?;
    let rest = &rest[colon + 1..];
    let start = rest.find('[')?;
    let mut depth = 0usize;
    let mut in_str = false;
    let mut esc = false;
    for (i, c) in rest[start..].char_indices() {
        if in_str {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(rest[start + 1..start + i].to_string());
                }
            }
            _ => {}
        }
    }
    None
}

fn lsp_split_objects(array: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut in_str = false;
    let mut esc = false;
    let mut start = None;
    for (i, c) in array.char_indices() {
        if in_str {
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' => {
                if depth == 0 {
                    start = Some(i);
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    if let Some(s) = start.take() {
                        out.push(array[s..=i].to_string());
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn lsp_position_to_offset(text: &str, line: usize, character: usize) -> usize {
    let mut offset = 0usize;
    let mut current = 0usize;
    while current < line {
        match text[offset..].find('\n') {
            Some(i) => {
                offset += i + 1;
                current += 1;
            }
            None => return text.len(),
        }
    }
    let mut units = 0usize;
    for (idx, ch) in text[offset..].char_indices() {
        if ch == '\n' || units >= character {
            return offset + idx;
        }
        units += ch.len_utf16();
        if units > character {
            return offset + idx;
        }
    }
    text.len()
}

fn lsp_apply_change(text: &str, change: &str) -> String {
    let new_text = lsp_json_get_string(change, "text").unwrap_or_default();
    let Some(range_pos) = change.find("\"range\"") else {
        return new_text;
    };
    let range = &change[range_pos..];
    let start_pos = range.find("\"start\"").unwrap_or(0);
    let end_pos = range.find("\"end\"").unwrap_or(range.len());
    let start_slice = &range[start_pos..end_pos];
    let end_slice = &range[end_pos..];
    let start_line = lsp_json_get_int(start_slice, "line").unwrap_or(0).max(0) as usize;
    let start_char = lsp_json_get_int(start_slice, "character")
        .unwrap_or(0)
        .max(0) as usize;
    let end_line = lsp_json_get_int(end_slice, "line").unwrap_or(0).max(0) as usize;
    let end_char = lsp_json_get_int(end_slice, "character").unwrap_or(0).max(0) as usize;
    let start = lsp_position_to_offset(text, start_line, start_char);
    let end = lsp_position_to_offset(text, end_line, end_char);
    if end < start || end > text.len() {
        return new_text;
    }
    let mut out = String::with_capacity(text.len() + new_text.len());
    out.push_str(&text[..start]);
    out.push_str(&new_text);
    out.push_str(&text[end..]);
    out
}

fn lsp_document_texts(
    open_docs: &std::collections::BTreeMap<String, LspDocument>,
    workspace_docs: &std::collections::BTreeMap<String, String>,
) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (uri, document) in open_docs {
        out.push((uri.clone(), document.text.clone()));
    }
    for (uri, text) in workspace_docs {
        if !open_docs.contains_key(uri) {
            out.push((uri.clone(), text.clone()));
        }
    }
    out
}

fn lsp_percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&value[index + 1..index + 3], 16) {
                out.push(byte);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn lsp_uri_to_path(uri: &str) -> Option<std::path::PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let decoded = lsp_percent_decode(rest);
    #[cfg(windows)]
    {
        Some(std::path::PathBuf::from(
            decoded.strip_prefix('/').unwrap_or(&decoded),
        ))
    }
    #[cfg(not(windows))]
    {
        Some(std::path::PathBuf::from(decoded))
    }
}

fn lsp_path_to_uri(path: &std::path::Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file://");
    #[cfg(windows)]
    out.push('/');
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn lsp_scan_workspace(root: &std::path::Path) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    let mut files = 0usize;
    while let Some((dir, depth)) = stack.pop() {
        if depth > 32 || files >= 5000 {
            break;
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let entry_type = match entry.file_type() {
                Ok(entry_type) => entry_type,
                Err(_) => continue,
            };
            if entry_type.is_dir() {
                if name.starts_with('.')
                    || matches!(
                        name.as_str(),
                        "target" | "node_modules" | "build" | "dist" | "__pycache__" | "venv"
                    )
                {
                    continue;
                }
                stack.push((entry.path(), depth + 1));
            } else if entry_type.is_file() && name.ends_with(".lynx") {
                if entry
                    .metadata()
                    .map(|m| m.len() > 1_048_576)
                    .unwrap_or(true)
                {
                    continue;
                }
                if let Ok(text) = std::fs::read_to_string(entry.path()) {
                    out.insert(lsp_path_to_uri(&entry.path()), text);
                    files += 1;
                }
            }
        }
    }
    out
}

struct LspDocument {
    text: String,
    version: i64,
}

struct LspDeclaration {
    name: String,
    kind: String,
    signature: String,
    line: usize,
    character: usize,
    uri: String,
}

struct LspCompletionItem {
    label: String,
    kind: i64,
    detail: String,
}

fn lsp_keywords() -> Vec<&'static str> {
    vec![
        "fn",
        "global",
        "func",
        "local",
        "lambda",
        "template",
        "build",
        "named",
        "extending",
        "class",
        "extends",
        "struct",
        "enum",
        "setup",
        "main",
        "return",
        "if",
        "elif",
        "else",
        "while",
        "for",
        "doWhile",
        "iterate",
        "forever",
        "switch",
        "case",
        "default",
        "try",
        "catch",
        "raise",
        "break",
        "continue",
        "restart",
        "new",
        "this",
        "super",
        "import",
        "importAs",
        "export",
        "const",
        "shared",
        "type",
        "of",
        "await",
        "exec",
        "codeblock",
        "inter",
        "true",
        "false",
        "none",
        "and",
        "or",
        "not",
        "xor",
        "is",
        "isnt",
    ]
}

fn lsp_types() -> Vec<&'static str> {
    vec![
        "any",
        "int",
        "float",
        "num",
        "char",
        "str",
        "bool",
        "numBool",
        "bit",
        "byte",
        "int8",
        "int16",
        "int32",
        "int64",
        "uint8",
        "uint16",
        "uint32",
        "uint64",
        "float32",
        "float64",
        "list",
        "tuple",
        "sentinel",
        "object",
        "codeblock",
        "function",
        "functionAddress",
        "bytes",
    ]
}

fn lsp_position_offset(text: &str, line: usize, character: usize) -> usize {
    let lines: Vec<&str> = text.split('\n').collect();
    let last = lines.len().saturating_sub(1);
    let line = line.min(last);
    let mut offset = 0usize;
    for l in lines.iter().take(line) {
        offset += l.chars().count() + 1;
    }
    offset + character.min(lines[line].chars().count())
}

fn lsp_ident_at(chars: &[char], from: usize) -> Option<(String, usize)> {
    let mut index = from.min(chars.len());
    while index < chars.len() && !(chars[index].is_ascii_alphanumeric() || chars[index] == '_') {
        index += 1;
    }
    let start = index;
    while index < chars.len() && (chars[index].is_ascii_alphanumeric() || chars[index] == '_') {
        index += 1;
    }
    if start == index {
        return None;
    }
    Some((chars[start..index].iter().collect(), index))
}

fn lsp_declaration_kind_value(kind: &str) -> i64 {
    match kind {
        "fn" | "global" | "func" | "local" | "lambda" | "async" => 12,
        "template" | "class" => 5,
        "struct" => 23,
        "enum" => 10,
        _ => 13,
    }
}

fn lsp_completion_kind(kind: &str) -> i64 {
    if ["fn", "global", "func", "local", "lambda", "async"].contains(&kind) {
        3
    } else if ["template", "class", "struct", "enum"].contains(&kind) {
        7
    } else {
        6
    }
}

fn lsp_declarations(uri: &str, text: &str) -> Vec<LspDeclaration> {
    let mut out = Vec::new();
    for (line_index, line) in text.lines().enumerate() {
        let trimmed = line.trim_start();
        let mut kind = String::new();
        let mut name = String::new();
        let mut signature = String::new();
        let mut character = 0usize;
        let mut found = false;
        for keyword in ["fn", "global", "func", "local", "lambda", "async"] {
            if let Some(rest) = trimmed.strip_prefix(keyword) {
                if !rest.starts_with(|c: char| c.is_whitespace()) {
                    continue;
                }
                let rest_trimmed = rest.trim_start();
                let rest_chars: Vec<char> = rest_trimmed.chars().collect();
                if let Some((candidate, after)) = lsp_ident_at(&rest_chars, 0) {
                    if rest_trimmed.chars().nth(after) == Some('(') {
                        kind = keyword.to_string();
                        name = candidate;
                        signature = line.trim().to_string();
                        character = line.find(&name[..]).unwrap_or(0);
                        found = true;
                    }
                }
            }
        }
        if !found {
            for keyword in ["template", "class", "struct", "enum"] {
                if let Some(rest) = trimmed.strip_prefix(keyword) {
                    if !rest.starts_with(|c: char| c.is_whitespace()) {
                        continue;
                    }
                    let rest_trimmed = rest.trim_start();
                    let rest_chars: Vec<char> = rest_trimmed.chars().collect();
                    if let Some((candidate, _after)) = lsp_ident_at(&rest_chars, 0) {
                        kind = keyword.to_string();
                        name = candidate;
                        signature = line.trim().to_string();
                        character = line.find(&name[..]).unwrap_or(0);
                        found = true;
                        break;
                    }
                }
            }
        }
        if !found {
            if let Some(rest) = trimmed.strip_prefix("build ") {
                let build_trimmed = rest.trim();
                let build_chars: Vec<char> = build_trimmed.chars().collect();
                if let Some((fn_name, after)) = lsp_ident_at(&build_chars, 0) {
                    let tail: String = build_trimmed.chars().skip(after).collect();
                    if let Some(named_position) = tail
                        .find("named ")
                        .map(|position| position + "named ".len())
                    {
                        let variable_part = tail[named_position..].trim();
                        if let Some((_variable, _)) =
                            lsp_ident_at(&variable_part.chars().collect::<Vec<char>>(), 0)
                        {
                            kind = "variable".to_string();
                            name = fn_name.clone();
                            signature = line.trim().to_string();
                            character = line.find(&fn_name[..]).unwrap_or(0);
                            found = true;
                        }
                    }
                }
            }
        }
        if !found {
            let without_const = trimmed.strip_prefix("const ").unwrap_or(trimmed);
            let tokens: Vec<&str> = without_const.split_whitespace().collect();
            if tokens.len() >= 3 && tokens[2] == "=" {
                kind = "variable".to_string();
                name = tokens[0].to_string();
                signature = line.trim().to_string();
                character = line.find(tokens[0]).unwrap_or(0);
                found = true;
            }
        }
        if found {
            out.push(LspDeclaration {
                name,
                kind,
                signature,
                line: line_index,
                character,
                uri: uri.to_string(),
            });
        }
    }
    out
}

fn lsp_documentation(name: &str) -> String {
    for page_name in [
        "functions.md",
        "templates.md",
        "classes.md",
        "types.md",
        "builtins.md",
    ] {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("docs")
            .join(page_name);
        if let Ok(text) = std::fs::read_to_string(&path) {
            let lines: Vec<&str> = text.lines().collect();
            for index in 0..lines.len() {
                let line = lines[index];
                let contains =
                    line.contains(&format!("`{name}`")) || line.contains(&format!("{name} ("));
                if !contains {
                    continue;
                }
                let mut heading = index;
                while heading > 0 && !lines[heading].starts_with('#') {
                    heading -= 1;
                }
                let end = (heading + 12).min(lines.len());
                let excerpt: Vec<&str> = lines[heading..end].to_vec();
                let joined = excerpt.join("\n").trim().to_string();
                if !joined.is_empty() {
                    return joined;
                }
            }
        }
    }
    String::new()
}

fn lsp_builtin_names() -> Vec<String> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("docs")
        .join("builtins.md");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let bytes = text.as_bytes();
    let mut names = std::collections::BTreeSet::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'`' {
            let mut end = index + 1;
            while end < bytes.len() && bytes[end] != b'`' {
                end += 1;
            }
            if end < bytes.len() && bytes[end] == b'(' {
                let word = text[index + 1..end].to_string();
                if !word.is_empty() {
                    names.insert(word);
                }
            }
            index = end + 1;
            continue;
        }
        index += 1;
    }
    names.into_iter().collect()
}

fn lsp_completion_json(uri: &str, text: &str, line: usize, character: usize) -> String {
    let offset = lsp_position_offset(text, line, character);
    let before = &text[..offset];
    let mut prefix_end = before.len();
    while prefix_end > 0 {
        let byte = before.as_bytes()[prefix_end - 1];
        if (byte as char).is_ascii_alphanumeric() || byte == b'_' {
            prefix_end -= 1;
        } else {
            break;
        }
    }
    let prefix = &before[prefix_end..];
    let mut items: std::collections::BTreeMap<String, LspCompletionItem> =
        std::collections::BTreeMap::new();
    for word in lsp_keywords() {
        if word.starts_with(prefix) {
            items.insert(
                word.to_string(),
                LspCompletionItem {
                    label: word.to_string(),
                    kind: 14,
                    detail: "Lynxer keyword/type".to_string(),
                },
            );
        }
    }
    for word in lsp_types() {
        if word.starts_with(prefix) {
            items
                .entry(word.to_string())
                .or_insert_with(|| LspCompletionItem {
                    label: word.to_string(),
                    kind: 14,
                    detail: "Lynxer keyword/type".to_string(),
                });
        }
    }
    for declaration in lsp_declarations(uri, text) {
        if declaration.name.starts_with(prefix) {
            let kind = lsp_completion_kind(&declaration.kind);
            items.insert(
                declaration.name.clone(),
                LspCompletionItem {
                    label: declaration.name.clone(),
                    kind,
                    detail: declaration.signature.clone(),
                },
            );
        }
    }
    for name in lsp_builtin_names() {
        if name.starts_with(prefix) {
            items
                .entry(name.clone())
                .or_insert_with(|| LspCompletionItem {
                    label: name.clone(),
                    kind: 3,
                    detail: "Lynxer built-in".to_string(),
                });
        }
    }
    let mut parts: Vec<String> = Vec::new();
    for item in items.values() {
        let start_character = character
            .saturating_sub(prefix.chars().count())
            .min(character);
        let edit_json = format!(
            "{{\"range\":{{\"start\":{{\"line\":{},\"character\":{}}},\"end\":{{\"line\":{},\"character\":{}}}}},\"newText\":\"{}\"}}",
            line, start_character, line, character, json_escape(&item.label)
        );
        let prefix_json = format!(
            "{{\"label\":\"{}\",\"kind\":{},\"detail\":\"{}\",\"data\":{{\"name\":\"{}\"}},\"textEdit\":",
            json_escape(&item.label), item.kind, json_escape(&item.detail), json_escape(&item.label)
        );
        let mut item_json = prefix_json;
        item_json.push_str(&edit_json);
        item_json.push('}');
        parts.push(item_json);
    }
    format!("{{\"isIncomplete\":false,\"items\":[{}]}}", parts.join(","))
}

fn lsp_hover_content(uri: &str, text: &str, name: &str) -> String {
    let mut declaration = None;
    for candidate in lsp_declarations(uri, text) {
        if candidate.name == name {
            declaration = Some(candidate);
            break;
        }
    }
    let mut content = format!("`{name}`");
    if let Some(declaration) = declaration {
        content = format!("```lynx\n{}\n```", declaration.signature);
    }
    let documentation = lsp_documentation(name);
    if !documentation.is_empty() {
        content = format!("{content}\n\n{documentation}");
    } else if lsp_builtin_names()
        .iter()
        .any(|candidate| candidate == name)
    {
        content = format!("{content}\n\nLynxer built-in function.");
    }
    content
}

fn lsp_word_at(text: &str, line: usize, character: usize) -> String {
    let Some(line_text) = text.lines().nth(line) else {
        return String::new();
    };
    let chars: Vec<char> = line_text.chars().collect();
    if character > chars.len() {
        return String::new();
    }
    let mut start = character.min(chars.len());
    let mut end = start;
    while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') {
        start -= 1;
    }
    while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') {
        end += 1;
    }
    chars[start..end].iter().collect()
}

/// Whole-word occurrences of `name` as `(line, start, end)` character columns.
fn lsp_occurrences(text: &str, name: &str) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    let name_chars: Vec<char> = name.chars().collect();
    if name_chars.is_empty() {
        return out;
    }
    for (line_index, line) in text.lines().enumerate() {
        let chars: Vec<char> = line.chars().collect();
        if chars.len() < name_chars.len() {
            continue;
        }
        let mut start = 0;
        while start + name_chars.len() <= chars.len() {
            if chars[start..start + name_chars.len()] == name_chars[..] {
                let before = if start > 0 { chars[start - 1] } else { ' ' };
                let after = chars.get(start + name_chars.len()).copied().unwrap_or(' ');
                if !before.is_alphanumeric()
                    && before != '_'
                    && !after.is_alphanumeric()
                    && after != '_'
                {
                    out.push((line_index, start, start + name_chars.len()));
                }
            }
            start += 1;
        }
    }
    out
}

fn lsp_publish_diagnostics(uri: &str, source_text: &str, version: i64) {
    let (warnings, result) = parse_source_with_warnings(
        source_text,
        std::path::Path::new(uri.trim_start_matches("file://")),
    );
    let mut diags = Vec::new();
    let mut push = |line: i32, column: i32, severity: i32, code: &str, message: String| {
        let start_line = (line - 1).max(0) as usize;
        let start_column = (column - 1).max(0) as usize;
        let start_range = format!("{{\"line\":{},\"character\":{}}}", start_line, start_column);
        let end_range = format!(
            "{{\"line\":{},\"character\":{}}}",
            start_line,
            start_column + 1
        );
        let range_json = format!("{{\"start\":{},\"end\":{}}}", start_range, end_range);
        diags.push(format!(
            "{{\"range\":{},\"severity\":{},\"source\":\"lynxer\",\"code\":\"{}\",\"message\":\"{}\"}}",
            range_json, severity, code, json_escape(&message)
        ));
    };
    for warning in &warnings {
        push(
            warning.line,
            warning.column,
            2,
            &warning.code(),
            warning.message.clone(),
        );
    }
    if let Err(error) = result {
        push(
            error.line,
            error.column,
            1,
            &error.code(),
            error.message.clone(),
        );
    }
    let message = format!(
        "{{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/publishDiagnostics\",\"params\":{{\"uri\":\"{}\",\"version\":{},\"diagnostics\":[{}]}}}}",
        json_escape(uri),
        version,
        diags.join(",")
    );
    lsp_send(&message);
}

fn executable_dir() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    exe.parent().map(|p| p.to_path_buf())
}

fn bobcat_ide_name() -> String {
    let base = "bobcat";
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

fn find_on_path(name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    for directory in std::env::split_paths(&path) {
        if directory.as_os_str().is_empty() {
            continue;
        }
        let candidate = directory.join(name);
        if candidate.is_file() {
            return Some(std::fs::canonicalize(&candidate).unwrap_or(candidate));
        }
    }
    None
}

fn find_bobcat_ide() -> Option<std::path::PathBuf> {
    let name = bobcat_ide_name();
    for variable in ["BOBCAT_IDE", "LYNXER_IDE"] {
        if let Ok(value) = std::env::var(variable) {
            if !value.is_empty() {
                let mut candidate = std::path::PathBuf::from(&value);
                if candidate.is_dir() {
                    candidate = candidate.join(&name);
                }
                if candidate.is_file() {
                    return std::fs::canonicalize(&candidate).ok().or(Some(candidate));
                }
                // Explicit override was set but invalid: do not fall back.
                return None;
            }
        }
    }
    let beside = executable_dir()?;
    let candidates = [
        beside.join(&name),
        beside.join("..").join("lib").join("lynxer").join(&name),
        beside
            .join("..")
            .join("bobcat")
            .join("target")
            .join("release")
            .join(&name),
        beside
            .join("..")
            .join("bobcat")
            .join("target")
            .join("debug")
            .join(&name),
        // Rust build layout: rust-lynxer/target/{debug,release}/lynxer-rust
        beside
            .join("..")
            .join("..")
            .join("..")
            .join("bobcat")
            .join("target")
            .join("release")
            .join(&name),
        beside
            .join("..")
            .join("..")
            .join("..")
            .join("bobcat")
            .join("target")
            .join("debug")
            .join(&name),
    ];
    for candidate in candidates {
        if candidate.is_file() {
            let resolved = std::fs::canonicalize(&candidate).unwrap_or(candidate);
            return Some(resolved);
        }
    }
    find_on_path(&name)
}

fn launch_bobcat_ide(arguments: &[String], terminal: bool, config: &Config) -> i32 {
    let flag = if terminal { "--cli-ide" } else { "--gui-ide" };
    if !terminal && !arguments.is_empty() {
        eprintln!(
            "{}",
            config.format(
                "error.flag_takes_no_arguments",
                "lynxer: {0} takes no arguments",
                "{0}",
                flag
            )
        );
        return 1;
    }
    if terminal && arguments.len() > 1 {
        eprintln!(
            "{}",
            config.format(
                "error.flag_takes_at_most_one_file",
                "lynxer: {0} takes at most one file",
                "{0}",
                flag
            )
        );
        return 1;
    }

    let Some(ide) = find_bobcat_ide() else {
        eprintln!("{}", config.format("error.bobcat_not_found", "lynxer: Bobcat ('{0}') was not found beside the interpreter, in <prefix>/lib/lynxer, in bobcat/target/{release,debug}, or in PATH", "{0}", &bobcat_ide_name()));
        eprintln!("{}", config.get("error.bobcat_not_found_help", "lynxer: build it with 'make buildBobcat' from the repo root, or set BOBCAT_IDE to its path"));
        return 1;
    };

    let interpreter = std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::canonicalize(&p).ok().or(Some(p)))
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    if interpreter.is_empty() {
        eprintln!(
            "{}",
            config.get(
                "error.cannot_locate_exe",
                "lynxer: cannot locate current executable"
            )
        );
        return 1;
    }

    let mut command = std::process::Command::new(&ide);
    if terminal {
        command.arg("--cli");
        if let Some(file) = arguments.first() {
            command.arg(file);
        }
    } else {
        command.arg("--gui");
        command.arg("--lynxer");
        command.arg(&interpreter);
    }
    match command.status() {
        Ok(status) => status.code().unwrap_or(1),
        Err(_) => {
            eprintln!(
                "{}",
                config.format(
                    "error.ide_start_failed",
                    "lynxer: could not start the IDE at '{0}'",
                    "{0}",
                    &ide.display().to_string()
                )
            );
            1
        }
    }
}

fn lsp_server(_config: &Config) -> i32 {
    let mut open_docs: std::collections::BTreeMap<String, LspDocument> =
        std::collections::BTreeMap::new();
    let mut workspace_docs: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();
    let mut workspace_root: Option<std::path::PathBuf> = None;
    while let Some(msg) = lsp_read_message() {
        let method = lsp_json_get_string(&msg, "method").unwrap_or_default();
        let id = lsp_json_get_int(&msg, "id");
        match method.as_str() {
            "initialize" => {
                let root = lsp_json_get_string(&msg, "rootUri")
                    .and_then(|uri| lsp_uri_to_path(&uri))
                    .or_else(|| {
                        lsp_json_get_string(&msg, "rootPath").map(std::path::PathBuf::from)
                    });
                if let Some(root) = root {
                    if root.is_dir() {
                        workspace_docs = lsp_scan_workspace(&root);
                        workspace_root = Some(root);
                    }
                }
                let result = r#"{"capabilities":{"textDocumentSync":2,"completionProvider":{"resolveProvider":true,"triggerCharacters":["."," "]},"hoverProvider":true,"definitionProvider":true,"referencesProvider":true,"renameProvider":true,"documentSymbolProvider":true,"workspaceSymbolProvider":true,"documentFormattingProvider":true},"serverInfo":{"name":"lynxer-rust-lsp","version":"0.1.0"}}"#;
                if let Some(id) = id {
                    lsp_send(&format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{}}}",
                        id, result
                    ));
                }
            }
            "initialized" => {}
            "shutdown" => {
                if let Some(id) = id {
                    lsp_send(&format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":null}}",
                        id
                    ));
                }
            }
            "exit" => break,
            "textDocument/didOpen" => {
                let uri = lsp_json_get_string(&msg, "uri").unwrap_or_default();
                let Some(text) = lsp_json_get_string(&msg, "text") else {
                    continue;
                };
                if !uri.is_empty() {
                    open_docs.insert(uri.clone(), LspDocument { text, version: 0 });
                    let stored = open_docs
                        .get(&uri)
                        .map(|document| document.text.clone())
                        .unwrap_or_default();
                    lsp_publish_diagnostics(&uri, &stored, 0);
                }
            }
            "textDocument/didChange" => {
                let uri = lsp_json_get_string(&msg, "uri").unwrap_or_default();
                if uri.is_empty() {
                    continue;
                }
                let changes = lsp_json_array(&msg, "contentChanges")
                    .map(|array| lsp_split_objects(&array))
                    .unwrap_or_default();
                let version = lsp_json_get_int(&msg, "version");
                let updated = {
                    let Some(document) = open_docs.get_mut(&uri) else {
                        continue;
                    };
                    for change in &changes {
                        document.text = lsp_apply_change(&document.text, change);
                    }
                    if let Some(version) = version {
                        document.version = version;
                    }
                    Some((document.text.clone(), document.version))
                };
                if let Some((stored, version)) = updated {
                    lsp_publish_diagnostics(&uri, &stored, version);
                }
            }
            "textDocument/didSave" => {
                let uri = lsp_json_get_string(&msg, "uri").unwrap_or_default();
                if let Some(document) = open_docs.get(&uri) {
                    lsp_publish_diagnostics(&uri, &document.text, document.version);
                }
            }
            "textDocument/didClose" => {
                let uri = lsp_json_get_string(&msg, "uri").unwrap_or_default();
                if !uri.is_empty() {
                    open_docs.remove(&uri);
                    lsp_send(&format!("{{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/publishDiagnostics\",\"params\":{{\"uri\":\"{}\",\"diagnostics\":[]}}}}", json_escape(&uri)));
                }
            }
            "workspace/didChangeWatchedFiles" => {
                if let Some(root) = &workspace_root {
                    workspace_docs = lsp_scan_workspace(root);
                }
            }
            "textDocument/formatting" => {
                let uri = lsp_json_get_string(&msg, "uri").unwrap_or_default();
                let text = open_docs
                    .get(&uri)
                    .map(|document| document.text.clone())
                    .unwrap_or_default();
                if let Some(id) = id {
                    if text.is_empty() {
                        lsp_send(&format!(
                            "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":[]}}",
                            id
                        ));
                    } else {
                        match formatter::format_source(&text, &uri, false) {
                            Ok(formatted) => {
                                let line_count = text.lines().count().max(1);
                                let end_char =
                                    text.lines().last().map(|l| l.chars().count()).unwrap_or(0);
                                let result = format!(
                                    "[{{\"range\":{{\"start\":{{\"line\":0,\"character\":0}},\"end\":{{\"line\":{},\"character\":{}}}}},\"newText\":\"{}\"}}]",
                                    line_count.saturating_sub(1),
                                    end_char,
                                    json_escape(&formatted)
                                );
                                lsp_send(&format!(
                                    "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{}}}",
                                    id, result
                                ));
                            }
                            Err(_) => {
                                lsp_send(&format!(
                                    "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":[]}}",
                                    id
                                ));
                            }
                        }
                    }
                }
            }
            "textDocument/completion" => {
                let uri = lsp_json_get_string(&msg, "uri").unwrap_or_default();
                let text = open_docs
                    .get(&uri)
                    .map(|document| document.text.clone())
                    .unwrap_or_default();
                let pos_idx = msg.find("\"position\"").unwrap_or(0);
                let pos_slice = &msg[pos_idx..];
                let line = lsp_json_get_int(pos_slice, "line").unwrap_or(0).max(0) as usize;
                let character =
                    lsp_json_get_int(pos_slice, "character").unwrap_or(0).max(0) as usize;
                let result = lsp_completion_json(&uri, &text, line, character);
                if let Some(id) = id {
                    lsp_send(&format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{}}}",
                        id, result
                    ));
                }
            }
            "completionItem/resolve" => {
                let name = lsp_json_get_string(&msg, "data")
                    .and_then(|data| lsp_json_get_string(&data, "name"))
                    .unwrap_or_default();
                let detail = lsp_documentation(&name);
                let item = format!(
                    "{{\"label\":{},\"kind\":3,\"detail\":\"{}\",\"data\":{{\"name\":\"{}\"}}}}",
                    lsp_json_get_string(&msg, "label").unwrap_or_default(),
                    json_escape(&detail),
                    json_escape(&name)
                );
                if let Some(id) = id {
                    lsp_send(&format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{}}}",
                        id, item
                    ));
                }
            }
            "textDocument/hover" => {
                let uri = lsp_json_get_string(&msg, "uri").unwrap_or_default();
                let text = open_docs
                    .get(&uri)
                    .map(|document| document.text.clone())
                    .unwrap_or_default();
                let pos_idx = msg.find("\"position\"").unwrap_or(0);
                let pos_slice = &msg[pos_idx..];
                let line = lsp_json_get_int(pos_slice, "line").unwrap_or(0).max(0) as usize;
                let character =
                    lsp_json_get_int(pos_slice, "character").unwrap_or(0).max(0) as usize;
                let name = lsp_word_at(&text, line, character);
                let content = lsp_hover_content(&uri, &text, &name);
                if let Some(id) = id {
                    let contents_json = format!(
                        "{{\"contents\":{{\"kind\":\"markdown\",\"value\":\"{}\"}}}}",
                        json_escape(&content)
                    );
                    lsp_send(&format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{}}}",
                        id, contents_json
                    ));
                }
            }
            "textDocument/definition" => {
                let uri = lsp_json_get_string(&msg, "uri").unwrap_or_default();
                let text = open_docs
                    .get(&uri)
                    .map(|document| document.text.clone())
                    .unwrap_or_default();
                let pos_idx = msg.find("\"position\"").unwrap_or(0);
                let pos_slice = &msg[pos_idx..];
                let line = lsp_json_get_int(pos_slice, "line").unwrap_or(0).max(0) as usize;
                let character =
                    lsp_json_get_int(pos_slice, "character").unwrap_or(0).max(0) as usize;
                let name = lsp_word_at(&text, line, character);
                let mut matches: Vec<String> = Vec::new();
                for (doc_uri, doc_text) in lsp_document_texts(&open_docs, &workspace_docs) {
                    for declaration in lsp_declarations(&doc_uri, &doc_text) {
                        if declaration.name != name {
                            continue;
                        }
                        let start_json = format!(
                            "{{\"line\":{},\"character\":{}}}",
                            declaration.line, declaration.character
                        );
                        let end_json = format!(
                            "{{\"line\":{},\"character\":{}}}",
                            declaration.line,
                            declaration.character + declaration.name.len()
                        );
                        let mut location = String::from("{\"uri\":\"");
                        location.push_str(&json_escape(&declaration.uri));
                        location.push_str("\",\"range\":{\"start\":");
                        location.push_str(&start_json);
                        location.push_str(",\"end\":");
                        location.push_str(&end_json);
                        location.push_str("}}");
                        matches.push(location);
                    }
                }
                let result = if matches.len() == 1 {
                    matches.into_iter().next().unwrap()
                } else {
                    format!("[{}]", matches.join(","))
                };
                if let Some(id) = id {
                    lsp_send(&format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{}}}",
                        id, result
                    ));
                }
            }
            "textDocument/references" => {
                let uri = lsp_json_get_string(&msg, "uri").unwrap_or_default();
                let text = open_docs
                    .get(&uri)
                    .map(|document| document.text.clone())
                    .unwrap_or_default();
                let pos_idx = msg.find("\"position\"").unwrap_or(0);
                let pos_slice = &msg[pos_idx..];
                let line = lsp_json_get_int(pos_slice, "line").unwrap_or(0).max(0) as usize;
                let character =
                    lsp_json_get_int(pos_slice, "character").unwrap_or(0).max(0) as usize;
                let name = lsp_word_at(&text, line, character);
                let mut refs: Vec<String> = Vec::new();
                for (doc_uri, doc_text) in lsp_document_texts(&open_docs, &workspace_docs) {
                    for (ref_line, start, end) in lsp_occurrences(&doc_text, &name) {
                        refs.push(format!(
                            "{{\"uri\":\"{}\",\"range\":{{\"start\":{{\"line\":{},\"character\":{}}},\"end\":{{\"line\":{},\"character\":{}}}}}}}",
                            json_escape(&doc_uri), ref_line, start, ref_line, end
                        ));
                    }
                }
                if let Some(id) = id {
                    lsp_send(&format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":[{}]}}",
                        id,
                        refs.join(",")
                    ));
                }
            }
            "textDocument/rename" => {
                let uri = lsp_json_get_string(&msg, "uri").unwrap_or_default();
                let text = open_docs
                    .get(&uri)
                    .map(|document| document.text.clone())
                    .unwrap_or_default();
                let new_name = lsp_json_get_string(&msg, "newName").unwrap_or_default();
                let pos_idx = msg.find("\"position\"").unwrap_or(0);
                let pos_slice = &msg[pos_idx..];
                let line = lsp_json_get_int(pos_slice, "line").unwrap_or(0).max(0) as usize;
                let character =
                    lsp_json_get_int(pos_slice, "character").unwrap_or(0).max(0) as usize;
                let name = lsp_word_at(&text, line, character);
                let result = if name.is_empty() || new_name.is_empty() || name == new_name {
                    "null".to_string()
                } else {
                    let mut changes: Vec<String> = Vec::new();
                    for (doc_uri, doc_text) in lsp_document_texts(&open_docs, &workspace_docs) {
                        let edits: Vec<String> = lsp_occurrences(&doc_text, &name)
                            .into_iter()
                            .map(|(line, start, end)| {
                                format!("{{\"range\":{{\"start\":{{\"line\":{},\"character\":{}}},\"end\":{{\"line\":{},\"character\":{}}}}},\"newText\":\"{}\"}}", line, start, line, end, json_escape(&new_name))
                            })
                            .collect();
                        if !edits.is_empty() {
                            changes.push(format!(
                                "\"{}\": [{}]",
                                json_escape(&doc_uri),
                                edits.join(",")
                            ));
                        }
                    }
                    if changes.is_empty() {
                        "null".to_string()
                    } else {
                        format!("{{\"changes\":{{{}}}}}", changes.join(","))
                    }
                };
                if let Some(id) = id {
                    lsp_send(&format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{}}}",
                        id, result
                    ));
                }
            }
            "workspace/symbol" => {
                let query = lsp_json_get_string(&msg, "query")
                    .unwrap_or_default()
                    .to_lowercase();
                let mut symbols: Vec<String> = Vec::new();
                for (uri, doc_text) in lsp_document_texts(&open_docs, &workspace_docs) {
                    for declaration in lsp_declarations(&uri, &doc_text) {
                        if !query.is_empty() && !declaration.name.to_lowercase().contains(&query) {
                            continue;
                        }
                        let start_json = format!(
                            "{{\"line\":{},\"character\":{}}}",
                            declaration.line, declaration.character
                        );
                        let end_json = format!(
                            "{{\"line\":{},\"character\":{}}}",
                            declaration.line,
                            declaration.character + declaration.name.len()
                        );
                        let mut location = String::from("{\"uri\":\"");
                        location.push_str(&json_escape(&uri));
                        location.push_str("\",\"range\":{\"start\":");
                        location.push_str(&start_json);
                        location.push_str(",\"end\":");
                        location.push_str(&end_json);
                        location.push_str("}}");
                        let mut symbol = String::from("{\"name\":\"");
                        symbol.push_str(&json_escape(&declaration.name));
                        symbol.push_str("\",\"kind\":");
                        symbol.push_str(&lsp_declaration_kind_value(&declaration.kind).to_string());
                        symbol.push_str(",\"containerName\":\"");
                        symbol.push_str(&json_escape(&declaration.kind));
                        symbol.push_str("\",\"location\":");
                        symbol.push_str(&location);
                        symbol.push('}');
                        symbols.push(symbol);
                    }
                }
                if let Some(id) = id {
                    lsp_send(&format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":[{}]}}",
                        id,
                        symbols.join(",")
                    ));
                }
            }
            "textDocument/documentSymbol" => {
                let uri = lsp_json_get_string(&msg, "uri").unwrap_or_default();
                let text = open_docs
                    .get(&uri)
                    .map(|document| document.text.clone())
                    .unwrap_or_default();
                let mut symbols: Vec<String> = Vec::new();
                for declaration in lsp_declarations(&uri, &text) {
                    let end_line_character = text
                        .lines()
                        .nth(declaration.line)
                        .map(|l| l.chars().count())
                        .unwrap_or(0);
                    let mut item = String::from("{\"name\":\"");
                    item.push_str(&json_escape(&declaration.name));
                    item.push_str(",\"kind\":");
                    item.push_str(&lsp_declaration_kind_value(&declaration.kind).to_string());
                    item.push_str(",\"detail\":\"");
                    item.push_str(&json_escape(&declaration.signature));
                    item.push_str("\",\"range\":{\"start\":{\"line\":");
                    item.push_str(&declaration.line.to_string());
                    item.push_str(",\"character\":0},\"end\":{\"line\":");
                    item.push_str(&declaration.line.to_string());
                    item.push_str(",\"character\":");
                    item.push_str(&end_line_character.to_string());
                    item.push_str("}},\"selectionRange\":{\"start\":{\"line\":");
                    item.push_str(&declaration.line.to_string());
                    item.push_str(",\"character\":");
                    item.push_str(&declaration.character.to_string());
                    item.push_str("},\"end\":{\"line\":");
                    item.push_str(&declaration.line.to_string());
                    item.push_str(",\"character\":");
                    item.push_str(&(declaration.character + declaration.name.len()).to_string());
                    item.push_str("}}}");
                    symbols.push(item);
                }
                if let Some(id) = id {
                    lsp_send(&format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":[{}]}}",
                        id,
                        symbols.join(",")
                    ));
                }
            }
            _ => {
                if let Some(id) = id {
                    lsp_send(&format!(
                        "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":null}}",
                        id
                    ));
                }
            }
        }
    }
    println!();
    0
}

fn usage() {
    print!(
        r###"
Usage:
  lynxer <file.lynx>                          Run a Lynxer source file
  lynxer --no-opt <file.lynx>                 Run without the AST optimizer
  lynxer --init [name]                        Scaffold a Lynxer project in the current directory
  lynxer --build                              Compile the project entry into build/
  lynxer --run                                Build the project, then run the result
  lynxer --lint <file.lynx>                   Check syntax and run static analysis
  lynxer --check <file.lynx>                  Parse a file and report syntax errors/warnings
  lynxer --debug <file.lynx> [args...]         Run with the source debugger
  lynxer --ast <file.lynx>                    Parse and print the abstract syntax tree
  lynxer --tokens <file.lynx>                 Dump lexer tokens
  lynxer --format <file.lynx>                 Rewrite a file with canonical spacing
  lynxer --format-oneline <file.lynx>         Collapse a file onto one physical line
  lynxer --compile <a.lynx> [options] [name]  Compile input files into one executable
      --include <file>                         Embed a module, native library or data file
      -o, --output <name>                      Name the output executable
  lynxer --emit-library <a.lynx> [options] [out.so]
                                              Build a .so exporting the program's `export`s, plus a matching .h
      --include <file>                         Embed a module, native library or data file
      --runtime <liblynxer.so>                 Use an explicit embedding runtime
      --cc <compiler>                          C++ compiler used to build the library
  lynxer --validate-executeable               Run the interpreter self-check
  lynxer --lsp                                Run the language server over stdio
  lynxer --version                            Print version
  lynxer --gui-ide                            Launch the Bobcat native GUI IDE
  lynxer --cli-ide [file.lynx]                Launch the Bobcat terminal IDE
  lynxer --list-stdlibs                       List available Lynxer stdlib modules
  lynxer --install                            Install under /usr (override with LYNXER_PREFIX)
  lynxer --uninstall                          Remove the installed interpreter

"###
    );
}

fn removed_flag(flag: &str, replacement: &str, config: &Config) -> i32 {
    let message = config.format(
        "error.removed_flag",
        "lynxer: '{0}' was removed with the bytecode backend",
        "{0}",
        flag,
    );
    eprint!("{message}");
    if !replacement.is_empty() {
        eprint!(
            "{}",
            config.format(
                "status.use_instead",
                "; use {0} instead",
                "{0}",
                replacement
            )
        );
    }
    eprintln!();
    1
}

fn read_source(display: &str, config: &Config) -> Result<String, String> {
    match std::fs::read_to_string(display) {
        Ok(source) => Ok(source),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(config.format(
            "error.file_not_found",
            "lynxer: file not found: '{0}'",
            "{0}",
            display,
        )),
        Err(error) => {
            let message = config.format(
                "error.could_not_read",
                "lynxer: could not read '{0}': {1}",
                "{0}",
                display,
            );
            Err(message.replace("{1}", &error.to_string()))
        }
    }
}

fn token_kind_name(kind: TokenKind) -> &'static str {
    match kind {
        TokenKind::End => "end",
        TokenKind::Identifier => "identifier",
        TokenKind::Number => "number",
        TokenKind::String => "string",
        TokenKind::Char => "char",
        TokenKind::InterpString => "interp-string",
        TokenKind::Symbol => "symbol",
    }
}

#[allow(dead_code)]
fn docstring(source: &str) -> Option<String> {
    if !source.starts_with("////") {
        return None;
    }
    let body = source.strip_prefix("////")?;
    let end = body.find("\n////")?;
    let text = body[..end]
        .lines()
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    Some(text)
}

fn list_stdlibs() -> i32 {
    // Mirror C++ `listStdlibs`: resolve the bundled stdlib beside the
    // executable (or `LYNXER_STDLIB`), not relative to the working directory.
    let root = lynxer_rust::module::stdlib_directory();
    if !root.is_dir() {
        println!("No stdlib directory found.");
        return 1;
    }
    let mut files = Vec::new();
    match std::fs::read_dir(&root) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                    continue;
                };
                if name.ends_with(".lynx") && path.is_file() {
                    files.push(name.to_string());
                }
            }
        }
        Err(error) => {
            println!("Could not read stdlib directory: {error}");
            return 1;
        }
    }
    files.sort();
    if files.is_empty() {
        println!("No Lynxer stdlib modules found.");
        return 0;
    }
    let mut entries = std::collections::BTreeMap::<String, Option<String>>::new();
    for name in files {
        let path = root.join(&name);
        {
            let Some(stem) = name.strip_suffix(".lynx") else {
                continue;
            };
            let description = std::fs::read_to_string(&path).ok().and_then(|source| {
                let s = source.trim_start();
                if !s.starts_with("////") {
                    return None;
                }
                let rest = &s[4..];
                // Match C++: only multiline doc blocks (content starts on next line)
                if !rest.starts_with('\n') && !rest.starts_with('\r') {
                    return None;
                }
                let end = rest.find("////")?;
                let mut body = rest[..end].to_string();
                if body.starts_with("\r\n") {
                    body = body[2..].to_string();
                } else if body.starts_with('\n') {
                    body.remove(0);
                }
                if body.ends_with('\n') {
                    body.pop();
                }
                if body.ends_with('\r') {
                    body.pop();
                }
                Some(body)
            });
            entries.entry(stem.to_string()).or_insert(description);
        }
    }
    println!("Available Lynxer stdlib modules:");
    for (name, description) in entries {
        println!();
        println!("  {name}");
        if let Some(text) = description {
            for line in text.lines() {
                let line = line.strip_suffix('\r').unwrap_or(line);
                if line.is_empty() {
                    println!();
                } else {
                    println!("    {line}");
                }
            }
        }
    }
    println!();
    0
}

fn append_u64(output: &mut Vec<u8>, value: u64) {
    output.extend_from_slice(&value.to_le_bytes());
}

fn append_blob(output: &mut Vec<u8>, value: &str) {
    append_u64(output, value.len() as u64);
    output.extend_from_slice(value.as_bytes());
}

fn append_bytes(output: &mut Vec<u8>, value: &[u8]) {
    append_u64(output, value.len() as u64);
    output.extend_from_slice(value);
}

#[derive(Clone)]
struct ArchiveModule {
    name: String,
    source: String,
    library: Vec<u8>,
    asset: Vec<u8>,
}

struct ProgramArchive {
    main_path: String,
    main_source: String,
    modules: Vec<ArchiveModule>,
}

const BUNDLE_MAGIC: &[u8; 10] = b"CLYXSRCPAY";

fn make_bundle_payload(archive: &ProgramArchive) -> Vec<u8> {
    make_bundle_body(archive)
}

#[allow(dead_code)]
fn append_bundle_trailer(output: &mut Vec<u8>, body: &[u8]) {
    output.extend_from_slice(body);
    output.extend_from_slice(BUNDLE_MAGIC);
    output.extend_from_slice(&(body.len() as u64).to_le_bytes());
}

fn read_bundled_payload(exe_path: &std::path::Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(exe_path).ok()?;
    if bytes.len() < 18 {
        return None;
    }
    let trailer_start = bytes.len() - 18;
    if &bytes[trailer_start..trailer_start + 10] != BUNDLE_MAGIC {
        return None;
    }
    let mut size_bytes = [0u8; 8];
    size_bytes.copy_from_slice(&bytes[trailer_start + 10..trailer_start + 18]);
    let size = u64::from_le_bytes(size_bytes) as usize;
    if size == 0 || size + 18 > bytes.len() {
        return None;
    }
    let body_start = bytes.len() - 18 - size;
    Some(bytes[body_start..body_start + size].to_vec())
}

fn decode_archive(body: &[u8]) -> Option<ProgramArchive> {
    let mut pos = 0usize;
    fn read_u64(data: &[u8], pos: &mut usize) -> Option<u64> {
        let end = pos.checked_add(8)?;
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(data.get(*pos..end)?);
        *pos = end;
        Some(u64::from_le_bytes(bytes))
    }
    fn read_blob(data: &[u8], pos: &mut usize) -> Option<String> {
        let len = read_u64(data, pos)? as usize;
        let end = pos.checked_add(len)?;
        let s = String::from_utf8(data.get(*pos..end)?.to_vec()).ok()?;
        *pos = end;
        Some(s)
    }
    fn read_bytes(data: &[u8], pos: &mut usize) -> Option<Vec<u8>> {
        let len = read_u64(data, pos)? as usize;
        let end = pos.checked_add(len)?;
        let b = data.get(*pos..end)?.to_vec();
        *pos = end;
        Some(b)
    }
    if read_u64(body, &mut pos)? != 2 {
        return None;
    }
    let main_path = read_blob(body, &mut pos)?;
    let main_source = read_blob(body, &mut pos)?;
    let count = read_u64(body, &mut pos)? as usize;
    let mut modules = Vec::new();
    for _ in 0..count {
        let name = read_blob(body, &mut pos)?;
        let source = read_blob(body, &mut pos)?;
        let library = read_bytes(body, &mut pos)?;
        let asset = read_bytes(body, &mut pos)?;
        modules.push(ArchiveModule {
            name,
            source,
            library,
            asset,
        });
    }
    if pos != body.len() {
        return None;
    }
    Some(ProgramArchive {
        main_path,
        main_source,
        modules,
    })
}

fn make_bundle_body(archive: &ProgramArchive) -> Vec<u8> {
    let mut payload = Vec::new();
    append_u64(&mut payload, 2);
    append_blob(&mut payload, &archive.main_path);
    append_blob(&mut payload, &archive.main_source);
    append_u64(&mut payload, archive.modules.len() as u64);
    for module in &archive.modules {
        append_blob(&mut payload, &module.name);
        append_blob(&mut payload, &module.source);
        append_bytes(&mut payload, &module.library);
        append_bytes(&mut payload, &module.asset);
    }
    payload
}

fn export_cpp_type(type_: lynxer_rust::ast::ExportType) -> &'static str {
    match type_ {
        lynxer_rust::ast::ExportType::Int64 => "int64_t",
        lynxer_rust::ast::ExportType::Float64 => "double",
        lynxer_rust::ast::ExportType::CString => "const char*",
        lynxer_rust::ast::ExportType::Bytes => "const uint8_t*",
        lynxer_rust::ast::ExportType::Void => "void",
    }
}

fn export_zero_value(type_: lynxer_rust::ast::ExportType) -> &'static str {
    match type_ {
        lynxer_rust::ast::ExportType::Int64 => "0",
        lynxer_rust::ast::ExportType::Float64 => "0.0",
        lynxer_rust::ast::ExportType::CString | lynxer_rust::ast::ExportType::Bytes => "nullptr",
        lynxer_rust::ast::ExportType::Void => "",
    }
}

fn platform_default_library_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.dll")
    } else if cfg!(target_os = "macos") {
        format!("lib{base}.dylib")
    } else {
        format!("lib{base}.so")
    }
}

fn runtime_library_name() -> &'static str {
    if cfg!(windows) {
        "lynxer_rust.dll"
    } else if cfg!(target_os = "macos") {
        "liblynxer_rust.dylib"
    } else {
        "liblynxer_rust.so"
    }
}

fn runtime_static_library_name() -> &'static str {
    if cfg!(windows) {
        "lynxer_rust.lib"
    } else {
        "liblynxer_rust.a"
    }
}

fn find_runtime(runtime: Option<&str>, exe_dir: &std::path::Path) -> Option<std::path::PathBuf> {
    find_runtime_named(runtime, exe_dir, runtime_library_name())
}

/// Directory containing `lynxer.h` for `--emit-library` shims: installed
/// layouts beside the executable, then the source tree above a `target`
/// build directory.
fn find_lynxer_include(exe_dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let mut candidates = vec![
        exe_dir.join("../include/lynxer"),
        exe_dir.join("../lib/lynxer"),
        exe_dir.join("../lib/lynxer/include"),
        std::path::PathBuf::from("lynxer"),
        std::path::PathBuf::from("../lynxer"),
        std::path::PathBuf::from("../../lynxer"),
    ];
    let mut ancestor = Some(exe_dir);
    for _ in 0..5 {
        let Some(directory) = ancestor else { break };
        candidates.push(directory.join("lynxer"));
        ancestor = directory.parent();
    }
    candidates
        .into_iter()
        .find(|directory| directory.join("lynxer.h").is_file())
}

fn find_runtime_named(
    runtime: Option<&str>,
    exe_dir: &std::path::Path,
    name: &str,
) -> Option<std::path::PathBuf> {
    if let Some(runtime) = runtime {
        let path = std::path::PathBuf::from(runtime);
        if path.exists() {
            return Some(path);
        }
        return None;
    }
    let mut candidates = vec![
        exe_dir.join(name),
        exe_dir.join("../lib").join(name),
        exe_dir.join("../lib/lynxer").join(name),
        std::path::PathBuf::from("rust-lynxer/target/release").join(name),
        std::path::PathBuf::from("target/release").join(name),
    ];
    // `cargo test` runs the binary from `target/debug/deps`, while the cdylib
    // may only have been built into `target/release` by an earlier step. Walk
    // the ancestors so both cargo profiles and installed layouts are found.
    let mut ancestor = Some(exe_dir);
    for _ in 0..4 {
        let Some(directory) = ancestor else { break };
        for profile in ["release", "debug"] {
            candidates.push(directory.join(profile).join(name));
        }
        ancestor = directory.parent();
    }
    candidates.into_iter().find(|path| path.exists())
}

fn archive_base_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Resolve a file named directly on the command line: the path as written when
/// it exists, otherwise the same search `import` uses. Mirrors C++
/// `resolveExplicitPath`.
fn resolve_explicit_path(given: &str) -> Option<String> {
    if std::path::Path::new(given).is_file() {
        return Some(given.to_string());
    }
    lynxer_rust::module::resolve_module_path(std::path::Path::new(""), given)
        .map(|path| path.to_string_lossy().into_owned())
}

/// Print a message with its derived `[LE### name]` prefix, matching C++
/// `failWith` in `lynxer/shell.cpp`.
fn fail_with(config: &Config, key: &str, fallback: &str, value: &str) {
    let message = config.format(key, fallback, "{0}", value);
    let code = lynxer_rust::error::code_name(&message);
    eprintln!("[{}] {}", lynxer_rust::error::display_code(&code), message);
}

/// Recursively collect `main_source` and every module it imports, then embed
/// each file named explicitly on the command line. Mirrors C++
/// `collectArchive` in `lynxer/shell.cpp`: source modules are embedded as text,
/// native modules as library bytes, and other inputs as data assets.
///
/// `Err(None)` means a source-located error was already printed.
fn collect_archive(
    main_path: &str,
    main_source: &str,
    extra_inputs: &[String],
    require_entry_points: bool,
) -> Result<Vec<ArchiveModule>, Option<String>> {
    let mut modules = Vec::new();
    let mut collected_sources = std::collections::BTreeSet::new();
    let mut collected_libraries = std::collections::BTreeSet::new();
    let mut collected_assets = std::collections::BTreeSet::new();
    let mut queue: Vec<(String, String, bool)> = vec![(
        main_path.to_string(),
        main_source.to_string(),
        require_entry_points,
    )];
    collected_sources.insert(main_path.to_string());

    let mut extra_keys = std::collections::BTreeSet::new();
    let mut record_extra_keys = |given: &str| {
        let bare = archive_base_name(given);
        extra_keys.insert(given.to_string());
        extra_keys.insert(bare.clone());
        if let Some(stem) = bare.strip_suffix(".lynx") {
            extra_keys.insert(stem.to_string());
        }
    };

    for given in extra_inputs {
        let native = lynxer_rust::module::is_native_library(given);
        let source_module = given.ends_with(".lynx");
        let Some(resolved) = resolve_explicit_path(given) else {
            return Err(Some(format!("input file '{given}' was not found")));
        };
        if native || source_module {
            record_extra_keys(given);
            record_extra_keys(&resolved);
        }
        if native {
            if !collected_libraries.insert(resolved.clone()) {
                continue;
            }
            let bytes = std::fs::read(&resolved)
                .map_err(|_| Some(format!("cannot read native module '{resolved}'")))?;
            modules.push(ArchiveModule {
                name: given.clone(),
                source: String::new(),
                library: bytes,
                asset: Vec::new(),
            });
            continue;
        }
        if !source_module {
            if !collected_assets.insert(resolved.clone()) {
                continue;
            }
            let bytes = std::fs::read(&resolved)
                .map_err(|_| Some(format!("cannot read included file '{resolved}'")))?;
            modules.push(ArchiveModule {
                name: given.clone(),
                source: String::new(),
                library: Vec::new(),
                asset: bytes,
            });
            continue;
        }
        if !collected_sources.insert(resolved.clone()) {
            continue;
        }
        let content = std::fs::read_to_string(&resolved)
            .map_err(|_| Some(format!("cannot read module '{resolved}'")))?;
        modules.push(ArchiveModule {
            name: given.clone(),
            source: content.clone(),
            library: Vec::new(),
            asset: Vec::new(),
        });
        queue.push((resolved, content, false));
    }

    while let Some((path, source, require_entry)) = queue.pop() {
        // The reference collector parses each module, so a syntax error fails
        // the build here instead of producing a broken executable.
        let parsed = if require_entry {
            lynxer_rust::parse_source_with_warnings(&source, std::path::Path::new(&path)).1
        } else {
            lynxer_rust::parse_library_with_warnings(&source, std::path::Path::new(&path)).1
        };
        if let Err(error) = parsed {
            eprintln!(
                "lynxer: {path}:{}:{}: [{}] {}",
                error.line,
                error.column,
                lynxer_rust::error::display_code(&error.code()),
                error.message
            );
            return Err(None);
        }
        let imports = lynxer_rust::module::collect_import_paths(&source).map_err(|error| {
            eprintln!(
                "lynxer: {path}:{}:{}: [{}] {}",
                error.line,
                error.column,
                lynxer_rust::error::display_code(&error.code()),
                error.message
            );
            None
        })?;
        let directory = std::path::Path::new(&path)
            .parent()
            .filter(|directory| !directory.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."));
        for import in imports {
            // An explicitly supplied input already satisfies the import.
            if extra_keys.contains(&import) {
                continue;
            }
            let native = lynxer_rust::module::is_native_library(&import);
            let Some(resolved) = lynxer_rust::module::resolve_module_path(directory, &import)
            else {
                return Err(Some(format!("module '{import}' was not found")));
            };
            let resolved = resolved.to_string_lossy().into_owned();
            if native {
                if !collected_libraries.insert(resolved.clone()) {
                    continue;
                }
                let bytes = std::fs::read(&resolved)
                    .map_err(|_| Some(format!("cannot read native module '{resolved}'")))?;
                modules.push(ArchiveModule {
                    name: import,
                    source: String::new(),
                    library: bytes,
                    asset: Vec::new(),
                });
                continue;
            }
            if !collected_sources.insert(resolved.clone()) {
                continue;
            }
            let content = std::fs::read_to_string(&resolved)
                .map_err(|_| Some(format!("cannot read module '{resolved}'")))?;
            modules.push(ArchiveModule {
                name: import,
                source: content.clone(),
                library: Vec::new(),
                asset: Vec::new(),
            });
            queue.push((resolved, content, false));
        }
    }
    Ok(modules)
}

fn generate_export_shim(
    exports: &[(String, lynxer_rust::ast::ExportSignature)],
    archive: &[u8],
) -> String {
    let mut out = String::new();
    out.push_str("// Generated by lynxer-rust --emit-library. Do not edit.\n");
    out.push_str("#include \"lynxer.h\"\n\n");
    out.push_str("#include <cstdint>\n#include <cstring>\n#include <vector>\n\n");
    out.push_str("static const unsigned char kLynxerArchive[] = {");
    for (index, byte) in archive.iter().enumerate() {
        if index % 16 == 0 {
            out.push_str("\n    ");
        }
        out.push_str(&format!("0x{byte:02X},"));
    }
    out.push_str("\n};\n\n");
    out.push_str("static LynxerEmbedContext* lynxer_export_context() {\n");
    out.push_str("    static LynxerEmbedContext* context = lynxer_embed_init(\n");
    out.push_str("        kLynxerArchive,\n");
    out.push_str("        static_cast<std::int64_t>(sizeof(kLynxerArchive)));\n");
    out.push_str("    return context;\n");
    out.push_str("}\n\n");
    out.push_str("static thread_local std::vector<std::uint8_t> lynxer_export_bytes;\n");
    out.push_str("static const std::uint8_t* lynxer_frame_bytes(const std::uint8_t* data,\n");
    out.push_str("                                              std::int64_t size) {\n");
    out.push_str("    if (size < 0) { return nullptr; }\n");
    out.push_str("    const std::size_t total = 8 + static_cast<std::size_t>(size);\n");
    out.push_str("    lynxer_export_bytes.assign(total, 0);\n");
    out.push_str("    for (int index = 0; index < 8; ++index) {\n");
    out.push_str("        lynxer_export_bytes[static_cast<std::size_t>(index)] =\n");
    out.push_str("            static_cast<std::uint8_t>(\n");
    out.push_str("                (static_cast<std::uint64_t>(size) >> (8 * index)) & 0xFF);\n");
    out.push_str("    }\n");
    out.push_str("    if (data != nullptr && size > 0) {\n");
    out.push_str("        std::memcpy(lynxer_export_bytes.data() + 8, data,\n");
    out.push_str("                    static_cast<std::size_t>(size));\n");
    out.push_str("    }\n");
    out.push_str("    return lynxer_export_bytes.data();\n");
    out.push_str("}\n\n");
    for (name, signature) in exports {
        let is_void = signature.return_type == lynxer_rust::ast::ExportType::Void;
        out.push_str(&format!(
            "extern \"C\" {} {}(",
            export_cpp_type(signature.return_type),
            name
        ));
        for (index, type_) in signature.parameters.iter().enumerate() {
            if index != 0 {
                out.push_str(", ");
            }
            if *type_ == lynxer_rust::ast::ExportType::Bytes {
                out.push_str(&format!(
                    "const std::uint8_t* a{index}, std::int64_t a{index}_length"
                ));
            } else {
                out.push_str(&format!("{} a{index}", export_cpp_type(*type_)));
            }
        }
        out.push_str(") {\n");
        out.push_str("    LynxerEmbedContext* context = lynxer_export_context();\n");
        if is_void {
            out.push_str("    if (context == nullptr) { return; }\n");
        } else {
            out.push_str(&format!(
                "    if (context == nullptr) {{ return {}; }}\n",
                export_zero_value(signature.return_type)
            ));
        }
        if !signature.parameters.is_empty() {
            out.push_str(&format!(
                "    LynxerFfiArg arguments[{}];\n",
                signature.parameters.len()
            ));
            out.push_str("    std::memset(arguments, 0, sizeof(arguments));\n");
            for (index, type_) in signature.parameters.iter().enumerate() {
                match type_ {
                    lynxer_rust::ast::ExportType::Int64 => {
                        out.push_str(&format!(
                            "    arguments[{index}].tag = LYNXER_FFI_ARG_INT;\n"
                        ));
                        out.push_str(&format!("    arguments[{index}].i = a{index};\n"));
                    }
                    lynxer_rust::ast::ExportType::Float64 => {
                        out.push_str(&format!(
                            "    arguments[{index}].tag = LYNXER_FFI_ARG_FLOAT;\n"
                        ));
                        out.push_str(&format!("    arguments[{index}].f = a{index};\n"));
                    }
                    lynxer_rust::ast::ExportType::CString => {
                        out.push_str(&format!(
                            "    arguments[{index}].tag = LYNXER_FFI_ARG_STRING;\n"
                        ));
                        out.push_str(&format!("    arguments[{index}].s = a{index};\n"));
                    }
                    lynxer_rust::ast::ExportType::Bytes => {
                        out.push_str(&format!(
                            "    arguments[{index}].tag = LYNXER_FFI_ARG_BYTES;\n"
                        ));
                        out.push_str(&format!("    arguments[{index}].data = a{index};\n"));
                        out.push_str(&format!(
                            "    arguments[{index}].data_length = a{index}_length;\n"
                        ));
                    }
                    lynxer_rust::ast::ExportType::Void => {}
                }
            }
        }
        out.push_str("    LynxerFfiResult result = {};\n");
        let args_expr = if signature.parameters.is_empty() {
            "nullptr"
        } else {
            "arguments"
        };
        out.push_str(&format!(
            "    if (lynxer_embed_call(context, \"{name}\", {args_expr}, {}, &result) != 0) {{\n",
            signature.parameters.len()
        ));
        if is_void {
            out.push_str("        return;\n    }\n");
        } else {
            out.push_str(&format!(
                "        return {};\n    }}\n",
                export_zero_value(signature.return_type)
            ));
        }
        match signature.return_type {
            lynxer_rust::ast::ExportType::Int64 => out.push_str("    return result.i;\n"),
            lynxer_rust::ast::ExportType::Float64 => out.push_str("    return result.f;\n"),
            lynxer_rust::ast::ExportType::CString => out.push_str("    return result.s;\n"),
            lynxer_rust::ast::ExportType::Bytes => {
                out.push_str("    return lynxer_frame_bytes(result.data, result.data_length);\n")
            }
            lynxer_rust::ast::ExportType::Void => out.push_str("    return;\n"),
        }
        out.push_str("}\n\n");
    }
    out
}

fn generate_export_header(
    exports: &[(String, lynxer_rust::ast::ExportSignature)],
    library_name: &str,
) -> String {
    let mut guard = String::from("LYNXER_EXPORT_");
    for character in library_name.chars() {
        if character.is_ascii_alphanumeric() {
            guard.push(character.to_ascii_uppercase());
        } else {
            guard.push('_');
        }
    }
    guard.push_str("_H");
    let mut out = String::new();
    out.push_str(&format!(
        "/* Generated by lynxer --emit-library for {library_name}. Do not edit. */\n"
    ));
    out.push_str(&format!("#ifndef {guard}\n#define {guard}\n\n"));
    out.push_str("#include <stdint.h>\n\n");
    out.push_str("#ifdef __cplusplus\nextern \"C\" {\n#endif\n\n");
    for (name, signature) in exports {
        out.push_str(&format!(
            "{} {}(",
            export_cpp_type(signature.return_type),
            name
        ));
        for (index, type_) in signature.parameters.iter().enumerate() {
            if index != 0 {
                out.push_str(", ");
            }
            if *type_ == lynxer_rust::ast::ExportType::Bytes {
                out.push_str(&format!("const uint8_t* a{index}, int64_t a{index}_length"));
            } else {
                out.push_str(&format!("{} a{index}", export_cpp_type(*type_)));
            }
        }
        out.push_str(");\n");
    }
    out.push_str("\n#ifdef __cplusplus\n}\n#endif\n\n#endif\n");
    out
}

fn generate_export_def(exports: &[(String, lynxer_rust::ast::ExportSignature)]) -> String {
    let mut out = String::from("EXPORTS\n");
    for (name, _) in exports {
        out.push_str(&format!("    {name}\n"));
    }
    out
}

fn generate_export_map(exports: &[(String, lynxer_rust::ast::ExportSignature)]) -> String {
    let mut out = String::from("{\n  global:\n");
    for (name, _) in exports {
        out.push_str(&format!("    {name};\n"));
    }
    out.push_str("  local:\n    *;\n};\n");
    out
}

fn emit_library(
    display: &str,
    extra_inputs: &[String],
    output: Option<&str>,
    runtime: Option<&str>,
    compiler: Option<&str>,
    config: &Config,
) -> i32 {
    let source = match read_source(display, config) {
        Ok(source) => source,
        Err(message) => {
            eprintln!("{message}");
            return 1;
        }
    };
    let path = std::path::Path::new(display);
    let report = match lynxer_rust::parse_library_from(&source, path) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("{}", render_error(display, &source, &error));
            return 1;
        }
    };
    if report.program.exports.is_empty() {
        fail_with(
            config,
            "error.emit_library_failed",
            "lynxer: emit-library failed: {0}",
            "the program declares no exported functions",
        );
        return 1;
    }

    let exports: Vec<(String, lynxer_rust::ast::ExportSignature)> = report
        .program
        .function_order
        .iter()
        .filter_map(|name| {
            report
                .program
                .exports
                .get(name)
                .map(|signature| (name.clone(), signature.clone()))
        })
        .collect();

    let modules = match collect_archive(display, &source, extra_inputs, false) {
        Ok(modules) => modules,
        Err(Some(err)) => {
            fail_with(
                config,
                "error.emit_library_failed",
                "lynxer: emit-library failed: {0}",
                &err,
            );
            return 1;
        }
        Err(None) => return 1,
    };

    let archive = ProgramArchive {
        main_path: display.to_string(),
        main_source: source,
        modules,
    };
    let archive_bytes = make_bundle_body(&archive);

    let base = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("lynxer_export");
    let out_path = output
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(platform_default_library_name(base)));
    let out_dir = out_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let _ = std::fs::create_dir_all(out_dir);
    let header_path = out_path.with_extension("h");
    let library_name = out_path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("lynxer_export")
        .to_string();
    let temp_dir = std::env::temp_dir().join(format!("lynxer-rust-emit-{}", std::process::id()));
    if let Err(error) = std::fs::create_dir_all(&temp_dir) {
        eprintln!(
            "{}",
            config.format(
                "error.emit_failed",
                "lynxer: emit-library failed: {0}",
                "{0}",
                &error.to_string()
            )
        );
        return 1;
    }
    let cpp_path = temp_dir.join("lynxer_export.cpp");
    let def_path = temp_dir.join("lynxer_export.def");
    let map_path = temp_dir.join("lynxer_export.map");

    if let Err(error) = std::fs::write(&cpp_path, generate_export_shim(&exports, &archive_bytes)) {
        eprintln!(
            "{}",
            config.format(
                "error.emit_failed",
                "lynxer: emit-library failed: {0}",
                "{0}",
                &error.to_string()
            )
        );
        return 1;
    }
    let _ = std::fs::write(&def_path, generate_export_def(&exports));
    let _ = std::fs::write(&map_path, generate_export_map(&exports));

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let runtime_path = find_runtime(runtime, &exe_dir);
    let Some(runtime_path) = runtime_path else {
        eprintln!("{}", config.format("error.emit_runtime_missing", "lynxer: emit-library failed: cannot find {0}; build Rust Lynxer first or pass --runtime <path>", "{0}", runtime_library_name()));
        return 1;
    };

    let compiler = compiler.unwrap_or("c++");
    let mut command = std::process::Command::new(compiler);
    command.arg("-std=c++17").arg("-O2");
    if let Some(include_dir) = find_lynxer_include(&exe_dir) {
        command.arg("-I").arg(&include_dir);
    }
    let source_dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    command.arg("-I").arg(source_dir);
    command.arg("-I").arg(out_dir);

    #[cfg(windows)]
    {
        command
            .args(["-shared"])
            .arg(&cpp_path)
            .arg("-o")
            .arg(&out_path)
            .arg(&runtime_path);
    }
    #[cfg(not(windows))]
    {
        command
            .args(["-fPIC", "-shared"])
            .arg(&cpp_path)
            .arg("-o")
            .arg(&out_path)
            .arg(&runtime_path);
        command.arg(format!("-Wl,--version-script={}", map_path.display()));
    }

    match command.status() {
        Ok(status) if status.success() => {
            let _ = std::fs::remove_file(&cpp_path);
            let _ = std::fs::remove_file(&def_path);
            let _ = std::fs::remove_file(&map_path);
            let _ = std::fs::remove_dir(&temp_dir);
            if let Err(error) = std::fs::write(
                &header_path,
                generate_export_header(&exports, &library_name),
            ) {
                fail_with(
                    config,
                    "error.emit_library_failed",
                    "lynxer: emit-library failed: {0}",
                    &format!(
                        "cannot write the header '{}': {error}",
                        header_path.display()
                    ),
                );
                return 1;
            }
            println!(
                "{}",
                config.format(
                    "status.emit_library_ok",
                    "Emitted library: {0}",
                    "{0}",
                    &out_path.display().to_string()
                )
            );
            println!(
                "{}",
                config.format(
                    "status.emit_header_ok",
                    "Emitted header: {0}",
                    "{0}",
                    &header_path.display().to_string()
                )
            );
            0
        }
        Ok(_) => {
            eprintln!(
                "{}",
                config.get(
                    "error.emit_compiler_failed",
                    "lynxer: emit-library failed: compiler invocation failed"
                )
            );
            1
        }
        Err(error) => {
            eprintln!(
                "{}",
                config.format(
                    "error.emit_failed",
                    "lynxer: emit-library failed: {0}",
                    "{0}",
                    &error.to_string()
                )
            );
            1
        }
    }
}

fn lint_file(display: &str, source: &str, config: &Config) -> i32 {
    let (warnings, report) = parse_source_with_warnings(source, std::path::Path::new(display));
    for warning in &warnings {
        eprintln!("{}", render_warning(display, warning));
    }
    let report = match report {
        Ok(report) => report,
        Err(error) => {
            eprintln!("{}", render_error(display, source, &error));
            return 1;
        }
    };
    let diagnostics = lint::analyze_lint(&report.program);
    let mut errors = 0usize;
    let mut warnings = warnings.len();
    for diagnostic in &diagnostics {
        if diagnostic.severity == lint::Severity::Error {
            errors += 1;
        } else {
            warnings += 1;
        }
        let code =
            lynxer_rust::error::display_code(&lynxer_rust::error::code_name(&diagnostic.message));
        eprint!("{display}");
        if diagnostic.line > 0 {
            eprint!(":{}", diagnostic.line);
            if diagnostic.column > 0 {
                eprint!(":{}", diagnostic.column);
            }
        }
        eprintln!(
            ": {}[{code}]: {}",
            diagnostic.severity.name(),
            diagnostic.message
        );
    }
    if errors != 0 {
        return 1;
    }
    println!(
        "{} ({warnings} warning(s))",
        config.format("status.lint_ok", "Lint OK: {0}", "{0}", display)
    );
    0
}

fn format_file(display: &str, source: &str, oneline: bool, config: &Config) -> i32 {
    match formatter::format_source(source, display, oneline) {
        Ok(formatted) => {
            if let Err(error) = std::fs::write(display, formatted) {
                eprintln!(
                    "{}: {error}",
                    config.format(
                        "error.could_not_write",
                        "lynxer: could not write '{0}'",
                        "{0}",
                        display,
                    )
                );
                return 1;
            }
        }
        Err(error) => {
            eprintln!("{}", render_error(display, source, &error));
            return 1;
        }
    }
    println!(
        "{}",
        config.format("status.format_ok", "Formatted {0}", "{0}", display)
    );
    0
}

fn compile_program(arguments: &[String], config: &Config) -> i32 {
    let mut inputs: Vec<String> = Vec::new();
    let mut output_name: Option<String> = None;
    let mut index = 0usize;
    while index < arguments.len() {
        let arg = &arguments[index];
        match arg.as_str() {
            "-o" | "--output" | "-name" | "--name" => {
                index += 1;
                let Some(name) = arguments.get(index) else {
                    eprintln!(
                        "{}",
                        config.format(
                            "error.requires_name",
                            "lynxer: {0} requires a name",
                            "{0}",
                            arg
                        )
                    );
                    return 1;
                };
                if output_name.is_some() {
                    eprintln!(
                        "{}",
                        config.get(
                            "error.output_given_twice",
                            "lynxer: the output name was given twice"
                        )
                    );
                    return 1;
                }
                output_name = Some(name.clone());
            }
            "--include" | "-i" => {
                index += 1;
                let Some(file) = arguments.get(index) else {
                    eprintln!(
                        "{}",
                        config.format(
                            "error.requires_file",
                            "lynxer: {0} requires a file",
                            "{0}",
                            arg
                        )
                    );
                    return 1;
                };
                inputs.push(file.clone()); // treated as extra; main is first .lynx
            }
            value if value.ends_with(".lynx") || lynxer_rust::module::is_native_library(value) => {
                inputs.push(value.to_string());
            }
            value => {
                if output_name.is_some() {
                    eprintln!(
                        "{}",
                        config.format(
                            "error.unexpected_extra_argument",
                            "lynxer: unexpected extra argument '{0}'",
                            "{0}",
                            value
                        )
                    );
                    return 1;
                }
                output_name = Some(value.to_string());
            }
        }
        index += 1;
    }
    if inputs.is_empty() {
        eprintln!(
            "{}",
            config.get(
                "error.compile_usage",
                "lynxer: --compile requires a .lynx file, optionally followed by --include <file> inputs and an output name"
            )
        );
        return 1;
    }
    if !inputs[0].ends_with(".lynx") {
        eprintln!(
            "{}",
            config.get(
                "error.first_input_not_lynx",
                "lynxer: the first input must be a .lynx program file"
            )
        );
        return 1;
    }
    let main = &inputs[0];
    let source = match read_source(main, config) {
        Ok(s) => s,
        Err(m) => {
            eprintln!("{m}");
            return 1;
        }
    };
    let extras: Vec<String> = inputs.iter().skip(1).cloned().collect();
    let modules = match collect_archive(main, &source, &extras, true) {
        Ok(modules) => modules,
        Err(Some(err)) => {
            fail_with(
                config,
                "error.compile_failed",
                "lynxer: compile failed: {0}",
                &err,
            );
            return 1;
        }
        Err(None) => return 1,
    };
    let archive = ProgramArchive {
        main_path: main.clone(),
        main_source: source,
        modules,
    };
    let body = make_bundle_payload(&archive);
    let out = output_name.unwrap_or_else(|| {
        std::path::Path::new(main)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("a.out")
            .to_string()
    });

    let temp_dir = std::env::temp_dir().join(format!("lynxer-compile-{}", std::process::id()));
    if let Err(error) = std::fs::create_dir_all(&temp_dir) {
        eprintln!(
            "{}",
            config.format(
                "error.compile_failed",
                "lynxer: compile failed: {0}",
                "{0}",
                &error.to_string()
            )
        );
        return 1;
    }
    let cpp_path = temp_dir.join("lynxer_main.cpp");
    // embed archive bytes as C array
    let mut shim = String::new();
    shim.push_str("#include <stdint.h>\n#include <stddef.h>\nextern \"C\" int lynxer_run_embedded_archive(const uint8_t* data, size_t len);\nstatic const uint8_t LYNXER_ARCHIVE[] = {");
    for (i, b) in body.iter().enumerate() {
        if i % 16 == 0 {
            shim.push_str("\n  ");
        }
        shim.push_str(&format!("{b},"));
    }
    shim.push_str("\n};\nint main(void){ return lynxer_run_embedded_archive(LYNXER_ARCHIVE, (size_t)sizeof(LYNXER_ARCHIVE)); }\n");
    if let Err(error) = std::fs::write(&cpp_path, shim) {
        eprintln!(
            "{}",
            config.format(
                "error.compile_failed",
                "lynxer: compile failed: {0}",
                "{0}",
                &error.to_string()
            )
        );
        return 1;
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| std::path::PathBuf::from("."));

    let try_link = |runtime_path: &std::path::Path| -> Result<bool, String> {
        let mut command = std::process::Command::new("c++");
        command
            .arg("-std=c++17")
            .arg("-O2")
            .arg(&cpp_path)
            .arg("-o")
            .arg(&out)
            .arg(runtime_path);
        let is_static = runtime_path.extension().and_then(|s| s.to_str()) == Some("a")
            || runtime_path.extension().and_then(|s| s.to_str()) == Some("lib");
        if is_static {
            #[cfg(not(windows))]
            {
                command.arg("-ldl").arg("-lpthread").arg("-lm").arg("-lffi");
            }
        } else if let Some(dir) = runtime_path.parent() {
            command.arg(format!("-Wl,-rpath,{}", dir.display()));
            command.arg("-Wl,-rpath,$ORIGIN");
        }
        match command.status() {
            Ok(status) => Ok(status.success()),
            Err(error) => Err(error.to_string()),
        }
    };

    let static_runtime = find_runtime_named(None, &exe_dir, runtime_static_library_name());
    let shared_runtime = find_runtime(None, &exe_dir);

    let mut linked = false;
    if let Some(rt) = static_runtime.as_ref() {
        match try_link(rt) {
            Ok(true) => {
                linked = true;
            }
            Ok(false) => {
                eprintln!(
                    "{}",
                    config.format(
                        "status.static_link_fallback",
                        "lynxer: note: static link with {0} failed, falling back to shared runtime",
                        "{0}",
                        &rt.display().to_string()
                    )
                );
                let _ = std::fs::remove_file(&out);
            }
            Err(e) => {
                eprintln!(
                    "{}",
                    config.format(
                        "error.compile_failed",
                        "lynxer: compile failed: {0}",
                        "{0}",
                        &e.to_string()
                    )
                );
                return 1;
            }
        }
    }
    let mut used_shared_runtime: Option<std::path::PathBuf> = None;
    if !linked {
        let Some(runtime_path) = shared_runtime else {
            eprintln!(
                "{}",
                config.format(
                    "error.compile_runtime_missing",
                    "lynxer: compile failed: cannot find {0}; build Rust Lynxer first",
                    "{0}",
                    runtime_library_name()
                )
            );
            return 1;
        };
        match try_link(&runtime_path) {
            Ok(true) => {
                linked = true;
                used_shared_runtime = Some(runtime_path.clone());
            }
            Ok(false) => {
                eprintln!(
                    "{}",
                    config.get(
                        "error.compile_compiler_failed",
                        "lynxer: compile failed: compiler invocation failed"
                    )
                );
                return 1;
            }
            Err(error) => {
                eprintln!(
                    "{}",
                    config.format(
                        "error.compile_failed",
                        "lynxer: compile failed: {0}",
                        "{0}",
                        &error.to_string()
                    )
                );
                return 1;
            }
        }
    }

    #[cfg(not(windows))]
    let _ = &used_shared_runtime;
    if linked {
        // A shared-runtime executable needs the DLL beside it on Windows.
        #[cfg(windows)]
        if let Some(runtime_path) = &used_shared_runtime {
            if let (Some(name), Some(directory)) = (
                runtime_path.file_name(),
                std::path::Path::new(&out).parent(),
            ) {
                let destination = directory.join(name);
                if destination != *runtime_path {
                    if let Err(error) = std::fs::copy(runtime_path, &destination) {
                        eprintln!(
                            "{}",
                            config.format(
                                "error.compile_failed",
                                "lynxer: compile failed: {0}",
                                "{0}",
                                &error.to_string()
                            )
                        );
                        return 1;
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&cpp_path);
        let _ = std::fs::remove_dir(&temp_dir);
        println!(
            "{}",
            config.format("status.compile_ok", "Compiled: {0}", "{0}", &out)
        );
        0
    } else {
        eprintln!(
            "{}",
            config.get(
                "error.compile_compiler_failed",
                "lynxer: compile failed: compiler invocation failed"
            )
        );
        1
    }
}

fn init_project(name: Option<&str>, config: &Config) -> i32 {
    let dir = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let project_name = name.map(|s| s.to_string()).unwrap_or_else(|| {
        dir.file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("lynxer-project")
            .to_string()
    });
    if project_name.is_empty()
        || project_name == "."
        || project_name == ".."
        || project_name == "/"
        || project_name.contains('/')
        || project_name.contains('\\')
    {
        eprintln!(
            "{}",
            config.format(
                "error.invalid_project_name",
                "lynxer: invalid project name '{0}'",
                "{0}",
                &project_name
            )
        );
        return 1;
    }

    let targets = ["README", "src/main.lynx", "lynxer.config", ".gitignore"];
    for target in targets {
        if dir.join(target).exists() {
            eprintln!("lynxer: '{target}' already exists; --init will not overwrite files");
            return 1;
        }
    }

    for directory in ["src", "build"] {
        if let Err(error) = std::fs::create_dir_all(dir.join(directory)) {
            eprintln!(
                "{}",
                config
                    .format(
                        "error.could_not_create_dir",
                        "lynxer: cannot create {0}/: {1}",
                        "{0}",
                        directory
                    )
                    .replace("{1}", &error.to_string())
            );
            return 1;
        }
    }

    let main_source = "fn setup(){}\n\nfn main(){\n    println(\"Hello, Lynxer!\");\n}\n";
    let project_config = format!(
        "# Lynxer project configuration.\n# entry: source file compiled by --build and executed by --run.\n# name:  executable name produced inside build/.\nname = {project_name}\nentry = src/main.lynx\n"
    );
    let readme = format!(
        "# {project_name}\n\nA Lynxer project.\n\nLayout:\n  README            this file\n  src/main.lynx     program entry point\n  lynxer.config     project settings (name, entry)\n  .gitignore        ignores build/\n  build/            compiled executables\n\nCommands:\n  lynxer --build    compile the entry into build/\n  lynxer --run      build, then run the result\n\nEdit src/main.lynx; change the entry point in lynxer.config.\n"
    );
    let gitignore = "build/\n";

    for (path, content) in [
        ("README", readme.as_str()),
        ("src/main.lynx", main_source),
        ("lynxer.config", project_config.as_str()),
        (".gitignore", gitignore),
    ] {
        if let Err(error) = std::fs::write(dir.join(path), content) {
            eprintln!(
                "lynxer: {}",
                config
                    .format("error.cannot_write", "cannot write '{0}'", "{0}", path)
                    .replace("lynxer: ", "")
            );
            let _ = error;
            return 1;
        }
    }

    println!(
        "Initialized Lynxer project '{}' in {}",
        project_name,
        dir.display()
    );
    println!("  README, src/main.lynx, lynxer.config, .gitignore, build/");
    println!("Run 'lynxer --run' to build and execute it.");
    0
}

fn read_project_config(
    path: &std::path::Path,
) -> Result<std::collections::HashMap<String, String>, String> {
    let text = std::fs::read_to_string(path).map_err(|_| {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("lynxer.config");
        format!("no {name} in the current directory (run 'lynxer --init' first)")
    })?;
    let mut values = std::collections::HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            values.insert(key.trim().to_string(), value.trim().to_string());
        }
    }
    Ok(values)
}

fn project_base_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
        .to_string()
}

fn run_project(_arguments: &[String], config: &Config) -> i32 {
    build_project(true, config)
}

fn build_project(run: bool, config: &Config) -> i32 {
    let dir = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let values = match read_project_config(&dir.join("lynxer.config")) {
        Ok(values) => values,
        Err(error) => {
            eprintln!("lynxer: {error}");
            return 1;
        }
    };

    let mut entry = values.get("entry").cloned().unwrap_or_default();
    if entry.is_empty() {
        entry = values.get("main").cloned().unwrap_or_default();
    }
    if entry.is_empty() {
        eprintln!(
            "{}",
            config.get(
                "error.project_no_entry",
                "lynxer: lynxer.config has no 'entry' key (expected e.g. 'entry = src/main.lynx')"
            )
        );
        return 1;
    }
    if !entry.ends_with(".lynx") {
        eprintln!("lynxer: project entry '{entry}' is not a .lynx file");
        return 1;
    }
    if !dir.join(&entry).is_file() {
        eprintln!(
            "{}",
            config.format(
                "error.project_entry_not_found",
                "lynxer: project entry not found: '{0}'",
                "{0}",
                &entry
            )
        );
        return 1;
    }

    let mut name = values.get("name").cloned().unwrap_or_default();
    if name.is_empty() {
        name = project_base_name(&entry);
        if name.ends_with(".lynx") {
            name.truncate(name.len() - 5);
        }
    }
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\\') {
        eprintln!("lynxer: invalid project name '{name}' in lynxer.config");
        return 1;
    }

    if let Err(error) = std::fs::create_dir_all(dir.join("build")) {
        eprintln!(
            "{}",
            config
                .format(
                    "error.could_not_create_dir",
                    "lynxer: cannot create {0}/: {1}",
                    "{0}",
                    "build"
                )
                .replace("{1}", &error.to_string())
        );
        return 1;
    }
    let extension = if cfg!(windows) { ".exe" } else { "" };
    let output_path = format!("build/{name}{extension}");
    let status = compile_program(&[entry, "-o".to_string(), output_path.clone()], config);
    if status != 0 {
        return status;
    }
    if !run {
        return 0;
    }

    let absolute = std::fs::canonicalize(&output_path).unwrap_or_else(|_| dir.join(&output_path));
    match std::process::Command::new(&absolute)
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit())
        .status()
    {
        Ok(status) => status.code().unwrap_or(1),
        Err(_) => {
            eprintln!(
                "{}",
                config.format(
                    "error.could_not_run_output",
                    "lynxer: could not run '{0}'",
                    "{0}",
                    &output_path
                )
            );
            1
        }
    }
}

/// Return the status a native module requested, clearing the shared request so
/// the process (or an embedding host) can run again, like the C++ shell's
/// `clearExitRequest` after catching `ExitControl`.
fn requested_exit(error: &lynxer_rust::Diagnostic) -> Option<i32> {
    let code = error.exit_code?;
    lynxer_rust::clear_exit_request(code);
    Some(code)
}

fn install_prefix() -> std::path::PathBuf {
    if let Ok(prefix) = std::env::var("LYNXER_PREFIX") {
        if !prefix.is_empty() {
            return std::path::PathBuf::from(prefix);
        }
    }
    if cfg!(windows) {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            if !local.is_empty() {
                return std::path::PathBuf::from(local)
                    .join("Programs")
                    .join("Lynxer");
            }
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            if !profile.is_empty() {
                return std::path::PathBuf::from(profile).join("Lynxer");
            }
        }
        std::path::PathBuf::from("Lynxer")
    } else {
        std::path::PathBuf::from("/usr")
    }
}

fn executable_name() -> String {
    if cfg!(windows) {
        "lynxer-rust.exe".to_string()
    } else {
        "lynxer-rust".to_string()
    }
}

fn directory_on_path(directory: &std::path::Path) -> bool {
    let Ok(path) = std::env::var("PATH") else {
        return false;
    };
    let Ok(wanted) = std::fs::canonicalize(directory) else {
        return false;
    };
    std::env::split_paths(&path).any(|entry| {
        std::fs::canonicalize(entry)
            .map(|candidate| candidate == wanted)
            .unwrap_or(false)
    })
}

fn find_install_source(exe_dir: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
    let mut candidates = vec![
        exe_dir.join(name),
        std::path::PathBuf::from(name),
        std::path::PathBuf::from("lynxer").join(name),
    ];
    let mut ancestor = Some(exe_dir);
    for _ in 0..6 {
        let Some(directory) = ancestor else { break };
        candidates.push(directory.join(name));
        candidates.push(directory.join("lynxer").join(name));
        ancestor = directory.parent();
    }
    candidates.into_iter().find(|path| path.exists())
}

fn copy_directory(source: &std::path::Path, destination: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(destination)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        let target = destination.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_directory(&path, &target)?;
        } else {
            std::fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

fn link_or_copy(target: &std::path::Path, link: &std::path::Path) -> std::io::Result<()> {
    let _ = std::fs::remove_file(link);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)
    }
    #[cfg(not(unix))]
    {
        std::fs::copy(target, link).map(|_| ())
    }
}

fn install_binary(uninstall: bool, config: &Config) -> i32 {
    let prefix = install_prefix();
    let lib_dir = prefix.join("lib").join("lynxer-rust");
    let bin_dir = prefix.join("bin");
    let binary_name = executable_name();
    let link_path = bin_dir.join(&binary_name);
    let installed_binary = lib_dir.join(&binary_name);

    if uninstall {
        let removed_link = match std::fs::remove_file(&link_path) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => {
                eprintln!(
                    "{}",
                    config
                        .format(
                            "error.could_not_remove",
                            "lynxer: could not remove {0}: {1}",
                            "{0}",
                            &link_path.display().to_string()
                        )
                        .replace("{1}", &error.to_string())
                );
                eprintln!(
                    "{}",
                    config.format(
                        "error.retry_permission",
                        "lynxer: re-run with permission to write {0} (for example with sudo)",
                        "{0}",
                        &prefix.display().to_string()
                    )
                );
                return 1;
            }
        };
        let removed_lib = match std::fs::remove_dir_all(&lib_dir) {
            Ok(()) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => {
                eprintln!(
                    "{}",
                    config
                        .format(
                            "error.could_not_remove",
                            "lynxer: could not remove {0}: {1}",
                            "{0}",
                            &lib_dir.display().to_string()
                        )
                        .replace("{1}", &error.to_string())
                );
                eprintln!(
                    "{}",
                    config.format(
                        "error.retry_permission",
                        "lynxer: re-run with permission to write {0} (for example with sudo)",
                        "{0}",
                        &prefix.display().to_string()
                    )
                );
                return 1;
            }
        };
        if !removed_link && !removed_lib {
            eprintln!(
                "{}",
                config.format(
                    "error.nothing_to_uninstall",
                    "lynxer: nothing to uninstall under {0}",
                    "{0}",
                    &prefix.display().to_string()
                )
            );
            return 1;
        }
        if removed_link {
            println!("Removed {}", link_path.display());
        }
        if removed_lib {
            println!("Removed {}", lib_dir.display());
        }
        return 0;
    }

    let exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            eprintln!(
                "{}",
                config.get(
                    "error.cannot_locate_exe",
                    &format!("lynxer: cannot locate current executable: {error}")
                )
            );
            return 1;
        }
    };
    let exe_dir = exe
        .parent()
        .map(|path| path.to_path_buf())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let Some(source_stdlib) = find_install_source(&exe_dir, "stdlib").filter(|p| p.is_dir()) else {
        eprintln!(
            "lynxer: install failed: stdlib directory not found beside {}\n             lynxer: build Lynxer first so its stdlib/ ships next to the interpreter",
            exe_dir.display()
        );
        return 1;
    };

    let result = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(&lib_dir)?;
        std::fs::create_dir_all(&bin_dir)?;
        let same = std::fs::canonicalize(&exe)
            .ok()
            .zip(std::fs::canonicalize(&installed_binary).ok())
            .map(|(left, right)| left == right)
            .unwrap_or(false);
        if !same {
            std::fs::copy(&exe, &installed_binary)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ =
                std::fs::set_permissions(&installed_binary, std::fs::Permissions::from_mode(0o755));
        }
        std::fs::remove_dir_all(lib_dir.join("stdlib")).ok();
        copy_directory(&source_stdlib, &lib_dir.join("stdlib"))?;
        if let Some(source_config) = find_install_source(&exe_dir, "lynxer.config") {
            std::fs::copy(source_config, lib_dir.join("lynxer.config"))?;
        }
        let runtime = if cfg!(windows) {
            "lynxer_rust.dll"
        } else if cfg!(target_os = "macos") {
            "liblynxer_rust.dylib"
        } else {
            "liblynxer_rust.so"
        };
        if let Some(source_runtime) = find_install_source(&exe_dir, runtime) {
            std::fs::copy(source_runtime, lib_dir.join(runtime))?;
        }
        for header in ["lynxer.h", "tool_abi.h", "ffi_abi.h"] {
            if let Some(source_header) = find_install_source(&exe_dir, header) {
                std::fs::copy(source_header, lib_dir.join(header))?;
            }
        }
        link_or_copy(&installed_binary, &link_path)
    })();

    if let Err(error) = result {
        eprintln!(
            "{}",
            config.format(
                "error.install_failed",
                "lynxer: install failed: {0}",
                "{0}",
                &error.to_string()
            )
        );
        eprintln!(
            "{}",
            config.format(
                "error.retry_permission",
                "lynxer: re-run with permission to write {0} (for example with sudo)",
                "{0}",
                &prefix.display().to_string()
            )
        );
        return 1;
    }

    println!("Installed {}", installed_binary.display());
    println!(
        "Linked {} -> {}",
        link_path.display(),
        installed_binary.display()
    );
    if !directory_on_path(&bin_dir) {
        println!(
            "Add {} to PATH to run `lynxer-rust` from any directory",
            bin_dir.display()
        );
    }
    0
}

fn run_compiled_payload() -> Option<i32> {
    let exe = std::env::current_exe().ok()?;
    let payload = read_bundled_payload(&exe)?;
    let archive = decode_archive(&payload)?;
    let _config = Config::load_defaults_and_files();
    match parse_source_from(
        &archive.main_source,
        std::path::Path::new(&archive.main_path),
    ) {
        Ok(report) => {
            lynxer_rust::report_optimization();
            match execute_program_from(&report.program, std::path::Path::new(".")) {
                Ok(()) => Some(0),
                Err(error) => {
                    if let Some(code) = requested_exit(&error) {
                        return Some(code);
                    }
                    eprintln!(
                        "{}",
                        render_error(&archive.main_path, &archive.main_source, &error)
                    );
                    Some(1)
                }
            }
        }
        Err(error) => {
            eprintln!(
                "{}",
                render_error(&archive.main_path, &archive.main_source, &error)
            );
            Some(1)
        }
    }
}

#[cfg(windows)]
fn init_windows_console() {
    unsafe {
        // Set console output/input to UTF-8; ignore failures (pipes/files are fine).
        const CP_UTF8: u32 = 65001;
        extern "system" {
            fn SetConsoleOutputCP(wCodePageID: u32) -> i32;
            fn SetConsoleCP(wCodePageID: u32) -> i32;
        }
        let _ = SetConsoleOutputCP(CP_UTF8);
        let _ = SetConsoleCP(CP_UTF8);
    }
}

#[cfg(not(windows))]
fn init_windows_console() {}

fn main() -> ExitCode {
    init_windows_console();
    // Bundled executable: if this binary carries a payload, run it.
    if let Some(code) = run_compiled_payload() {
        return if code == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let config = Config::load_defaults_and_files();
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    let mut optimizer_disabled = false;
    let mut retained: Vec<String> = Vec::new();
    for argument in arguments.drain(..) {
        if argument == "--no-opt" || argument == "-no-opt" {
            optimizer_disabled = true;
        } else {
            retained.push(argument);
        }
    }
    arguments = retained;

    if arguments.is_empty() {
        usage();
        return ExitCode::SUCCESS;
    }
    if arguments[0] == "--gui-ide" {
        let code = launch_bobcat_ide(&arguments[1..], false, &config);
        return if code == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if arguments[0] == "--cli-ide" || arguments[0] == "-cli-ide" {
        let code = launch_bobcat_ide(&arguments[1..], true, &config);
        return if code == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if arguments[0] == "--list-stdlibs" {
        if arguments.len() != 1 {
            eprintln!(
                "{}",
                config.get(
                    "error.list_stdlibs_args",
                    "lynxer: --list-stdlibs does not take arguments"
                )
            );
            return ExitCode::FAILURE;
        }
        return if list_stdlibs() == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if matches!(
        arguments[0].as_str(),
        "--view-bytecode" | "--inspect-bytecode" | "--bytecode"
    ) {
        return if removed_flag(&arguments[0], "lynxer --compile", &config) == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if matches!(
        arguments[0].as_str(),
        "--compile" | "-c" | "--c" | "--compiler" | "-compiler"
    ) {
        return if compile_program(&arguments[1..], &config) == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if arguments[0] == "--init" {
        let name = arguments.get(1).map(|s| s.as_str());
        if arguments.len() > 2 {
            eprintln!(
                "{}",
                config.get(
                    "error.init_too_many_args",
                    "lynxer: --init takes at most one project name"
                )
            );
            return ExitCode::FAILURE;
        }
        return if init_project(name, &config) == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if arguments[0] == "--run-project" || arguments[0] == "-run" || arguments[0] == "--run" {
        let code = run_project(&arguments[1..], &config);
        return ExitCode::from(code.clamp(0, 255) as u8);
    }
    if arguments[0] == "--build" {
        let code = build_project(false, &config);
        return ExitCode::from(code.clamp(0, 255) as u8);
    }
    if arguments[0] == "--install" || arguments[0] == "--uninstall" {
        return if install_binary(arguments[0] == "--uninstall", &config) == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if arguments[0] == "--repl" {
        return if repl(&config) == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if arguments[0] == "--debug" {
        if arguments.len() < 2 {
            eprintln!(
                "{}",
                config.format(
                    "error.requires_source_file",
                    "lynxer: {0} requires a source file",
                    "{0}",
                    "--debug"
                )
            );
            return ExitCode::FAILURE;
        }
        let mut breakpoints = std::collections::BTreeSet::<i32>::new();
        let mut display: Option<String> = None;
        let mut i = 1usize;
        while i < arguments.len() {
            if arguments[i] == "--break" {
                i += 1;
                if let Some(v) = arguments.get(i) {
                    if let Ok(n) = v.parse::<i32>() {
                        breakpoints.insert(n);
                    }
                }
            } else if display.is_none() {
                display = Some(arguments[i].clone());
            }
            i += 1;
        }
        let Some(display) = display else {
            eprintln!(
                "{}",
                config.format(
                    "error.requires_source_file",
                    "lynxer: {0} requires a source file",
                    "{0}",
                    "--debug"
                )
            );
            return ExitCode::FAILURE;
        };
        let source = match read_source(&display, &config) {
            Ok(s) => s,
            Err(m) => {
                eprintln!("{m}");
                return ExitCode::FAILURE;
            }
        };
        match parse_source_from(&source, std::path::Path::new(&display)) {
            Ok(report) => {
                lynxer_rust::report_optimization();
                match lynxer_rust::execute_program_debug_with_source(
                    &report.program,
                    std::path::Path::new(&display)
                        .parent()
                        .unwrap_or(std::path::Path::new(".")),
                    breakpoints,
                    &source,
                ) {
                    Ok(()) => return ExitCode::SUCCESS,
                    Err(error) => {
                        if let Some(code) = requested_exit(&error) {
                            return ExitCode::from(code.clamp(0, 255) as u8);
                        }
                        eprintln!("{}", render_error(&display, &source, &error));
                        return ExitCode::FAILURE;
                    }
                }
            }
            Err(error) => {
                eprintln!("{}", render_error(&display, &source, &error));
                return ExitCode::FAILURE;
            }
        }
    }
    if arguments[0] == "--lsp" {
        // The C++ interpreter has no `--lsp` command (its LSP is the Python
        // `lynxer/lsp.py`), so this always uses the Rust language server.
        return if lsp_server(&config) == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if arguments[0] == "--emit-library" {
        let mut source: Option<String> = None;
        let mut output: Option<String> = None;
        let mut runtime: Option<String> = None;
        let mut compiler: Option<String> = None;
        let mut extra_inputs: Vec<String> = Vec::new();
        let mut index = 1usize;
        while index < arguments.len() {
            let arg = arguments[index].as_str();
            match arg {
                "-o" | "--output" => {
                    index += 1;
                    let Some(value) = arguments.get(index) else {
                        eprintln!(
                            "{}",
                            config.format(
                                "error.requires_name",
                                "lynxer: {0} requires a name",
                                "{0}",
                                arg,
                            )
                        );
                        return ExitCode::FAILURE;
                    };
                    if output.is_some() {
                        eprintln!(
                            "{}",
                            config.get(
                                "error.output_given_twice",
                                "lynxer: the output name was given twice"
                            )
                        );
                        return ExitCode::FAILURE;
                    }
                    output = Some(value.clone());
                }
                "--runtime" => {
                    index += 1;
                    let Some(value) = arguments.get(index) else {
                        eprintln!(
                            "{}",
                            config.format(
                                "error.runtime_requires_path",
                                "lynxer: --runtime requires a library path",
                                "{0}",
                                "",
                            )
                        );
                        return ExitCode::FAILURE;
                    };
                    runtime = Some(value.clone());
                }
                "--cc" => {
                    index += 1;
                    let Some(value) = arguments.get(index) else {
                        eprintln!(
                            "{}",
                            config.format(
                                "error.cc_requires_command",
                                "lynxer: --cc requires a compiler command",
                                "{0}",
                                "",
                            )
                        );
                        return ExitCode::FAILURE;
                    };
                    compiler = Some(value.clone());
                }
                "--include" => {
                    index += 1;
                    let Some(value) = arguments.get(index) else {
                        eprintln!(
                            "{}",
                            config.format(
                                "error.requires_file",
                                "lynxer: {0} requires a file",
                                "{0}",
                                "--include"
                            )
                        );
                        return ExitCode::FAILURE;
                    };
                    extra_inputs.push(value.clone());
                }
                value
                    if value.ends_with(".lynx")
                        || lynxer_rust::module::is_native_library(value) =>
                {
                    if source.is_none() {
                        source = Some(value.to_string());
                    } else {
                        // Extra module input (C++: positional .lynx/.so after main).
                        extra_inputs.push(value.to_string());
                    }
                }
                value => {
                    if output.is_none() {
                        output = Some(value.to_string());
                    } else {
                        eprintln!(
                            "{}",
                            config.format(
                                "error.unexpected_extra_argument",
                                "lynxer: unexpected extra argument '{0}'",
                                "{0}",
                                value
                            )
                        );
                        return ExitCode::FAILURE;
                    }
                }
            }
            index += 1;
        }
        let Some(source) = source else {
            eprintln!(
                "{}",
                config.get(
                    "error.emit_library_usage",
                    "lynxer: --emit-library requires a .lynx program file, optionally followed by --include <file> inputs and an output path"
                )
            );
            return ExitCode::FAILURE;
        };
        if !source.ends_with(".lynx") {
            eprintln!(
                "{}",
                config.get(
                    "error.emit_library_usage",
                    "lynxer: --emit-library requires a .lynx program file, optionally followed by --include <file> inputs and an output path"
                )
            );
            return ExitCode::FAILURE;
        }
        return if emit_library(
            &source,
            &extra_inputs,
            output.as_deref(),
            runtime.as_deref(),
            compiler.as_deref(),
            &config,
        ) == 0
        {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    if arguments[0] == "--validate-executeable" || arguments[0] == "--validate-executable" {
        return if validate::validate_interpreter() == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if matches!(
        arguments[0].as_str(),
        "--lint" | "--format" | "--format-oneline"
    ) {
        if arguments.len() != 2 {
            eprintln!(
                "{}",
                config.format(
                    "error.requires_one_file",
                    "lynxer: {0} requires exactly one file argument",
                    "{0}",
                    &arguments[0],
                )
            );
            return ExitCode::FAILURE;
        }
        let flag = arguments[0].as_str();
        let display = arguments[1].as_str();
        let source = match read_source(display, &config) {
            Ok(source) => source,
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::FAILURE;
            }
        };
        let status = if flag == "--lint" {
            lint_file(display, &source, &config)
        } else {
            format_file(display, &source, flag == "--format-oneline", &config)
        };
        return if status == 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    match arguments[0].as_str() {
        "--version" | "-v" => {
            let version = config.get("version", "0.0.0");
            println!(
                "{}",
                config.format("version.line", "Lynxer {0}", "{0}", &version)
            );
            return ExitCode::SUCCESS;
        }
        "--help" | "-h" => {
            usage();
            return ExitCode::SUCCESS;
        }
        _ => {}
    }

    let (mode, display) = match arguments[0].as_str() {
        "--tokens" => ("tokens", arguments.get(1)),
        "--ast" => ("ast", arguments.get(1)),
        "--check" => ("check", arguments.get(1)),
        // C++ treats unknown flags as file paths; preserve that behavior.
        _ => ("run", arguments.first()),
    };
    let Some(display) = display else {
        eprintln!(
            "{}",
            config.format(
                "error.requires_one_file",
                "lynxer: {0} requires exactly one file argument",
                "{0}",
                &arguments[0]
            )
        );
        return ExitCode::FAILURE;
    };

    let source = match read_source(display, &config) {
        Ok(source) => source,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::FAILURE;
        }
    };

    if mode == "tokens" {
        match Lexer::new(&source).scan() {
            Ok(tokens) => {
                for token in tokens {
                    println!(
                        "{}:{}:{} {} {:?}",
                        token.line,
                        token.column,
                        token.kind as i32,
                        token_kind_name(token.kind),
                        token.text
                    );
                }
                return ExitCode::SUCCESS;
            }
            Err(error) => {
                eprintln!(
                    "{}:{}:{}: {}",
                    display, error.line, error.column, error.message
                );
                return ExitCode::FAILURE;
            }
        }
    }

    if mode == "ast" {
        return match parse_source_from(&source, std::path::Path::new(display)) {
            Ok(report) => {
                println!("{:#?}", report.program);
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{}", render_error(display, &source, &error));
                ExitCode::FAILURE
            }
        };
    }

    if mode == "check" {
        let (warnings, result) = parse_source_with_warnings(&source, std::path::Path::new(display));
        for warning in &warnings {
            eprintln!("{}", render_warning(display, warning));
        }
        return match result {
            Ok(_) => {
                println!("OK: {}", display);
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{}", render_error(display, &source, &error));
                ExitCode::FAILURE
            }
        };
    }

    let (warnings, report) = parse_source_with_warnings(&source, std::path::Path::new(display));
    // The reference parser prints warnings as it goes, so warnings collected
    // before a later syntax error must still appear before the error itself.
    for warning in &warnings {
        eprintln!("{}", render_warning(display, warning));
    }
    match report {
        Ok(report) => {
            let source_directory = std::path::Path::new(display)
                .parent()
                .filter(|directory| !directory.as_os_str().is_empty())
                .unwrap_or_else(|| std::path::Path::new("."));
            lynxer_rust::set_optimizer_enabled(!optimizer_disabled);
            lynxer_rust::install_interrupt_handler();
            let mut pargs = vec![display.to_string()];
            // pass through any args after the script name
            let raw: Vec<String> = std::env::args().collect();
            if let Some(pos) = raw.iter().position(|a| a == display) {
                pargs.extend(raw.iter().skip(pos + 1).cloned());
            }
            lynxer_rust::set_program_args(pargs);
            match execute_program_from(&report.program, source_directory) {
                Ok(()) => {
                    lynxer_rust::report_optimization();
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    if let Some(code) = requested_exit(&error) {
                        return ExitCode::from(code.clamp(0, 255) as u8);
                    }
                    eprintln!("{}", render_error(display, &source, &error));
                    ExitCode::FAILURE
                }
            }
        }
        Err(error) => {
            eprintln!("{}", render_error(display, &source, &error));
            ExitCode::FAILURE
        }
    }
}
