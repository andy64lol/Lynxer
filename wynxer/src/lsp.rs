//! Minimal stdio language server for `.wynx` and `.wpf`.
//!
//! Implements the LSP handshake (`initialize`, `initialized`, `shutdown`,
//! `exit`) and publishes parse diagnostics on `textDocument/didOpen` and
//! `didChange`. It is deliberately small: no semantic tokens or completions
//! yet — those are tracked separately in `todo.md`.

use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

fn read_message(input: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some(value) = trimmed.strip_prefix("Content-Length:") {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let Some(length) = length else {
        return Ok(None);
    };
    let mut buffer = vec![0u8; length];
    input.read_exact(&mut buffer)?;
    let text = String::from_utf8_lossy(&buffer);
    Ok(serde_json::from_str(&text).ok())
}

fn write_message(output: &mut impl Write, value: &Value) -> io::Result<()> {
    let text = serde_json::to_string(value).unwrap_or_default();
    write!(output, "Content-Length: {}\r\n\r\n{}", text.len(), text)?;
    output.flush()
}

fn diagnose(uri: &str, text: &str) -> Value {
    let result = if uri.ends_with(".wpf") {
        crate::wpf::parse(text).map(|_| ())
    } else {
        crate::parser::parse_module(text).map(|_| ())
    };
    let diagnostics = match result {
        Ok(()) => Vec::new(),
        Err(message) => {
            let (_, line, column) = crate::diagnostic::extract_location(&message);
            vec![json!({
                "range": {
                    "start": { "line": line.saturating_sub(1), "character": column.saturating_sub(1) },
                    "end": { "line": line.saturating_sub(1), "character": column }
                },
                "severity": 1,
                "source": "wynxer",
                "message": message
            })]
        }
    };
    json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": { "uri": uri, "diagnostics": diagnostics }
    })
}

/// Run the stdio loop until `exit` or EOF.
pub fn serve() -> io::Result<()> {
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let stdout = io::stdout();
    let mut output = stdout.lock();
    let mut shutdown = false;

    while let Some(message) = read_message(&mut input)? {
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let id = message.get("id").cloned();
        match method {
            "initialize" => {
                write_message(&mut output, &json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "capabilities": {
                            "textDocumentSync": 1,
                            "hoverProvider": false,
                            "completionProvider": null
                        },
                        "serverInfo": { "name": "wynxer", "version": "0.1.0" }
                    }
                }))?;
            }
            "initialized" => {}
            "textDocument/didOpen" | "textDocument/didChange" => {
                let uri = message
                    .pointer("/params/textDocument/uri")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let text = message
                    .pointer("/params/textDocument/text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                write_message(&mut output, &diagnose(&uri, &text))?;
            }
            "shutdown" => {
                write_message(&mut output, &json!({
                    "jsonrpc": "2.0", "id": id, "result": null
                }))?;
                shutdown = true;
            }
            "exit" => break,
            _ => {
                if id.is_some() {
                    write_message(&mut output, &json!({
                        "jsonrpc": "2.0", "id": id, "result": null
                    }))?;
                }
            }
        }
    }
    if !shutdown {
        // EOF without shutdown is normal when an editor closes the pipe.
    }
    Ok(())
}
