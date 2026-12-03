//! Rust port of `lynxer/lexer.cpp`.
//!
//! Keeps the C++ semantics: interpolated strings inside printf()/printlnf(),
//! `inter"..."` raw strings, delimited `///`/`////` comments, multi-character
//! operators, byte ranges for tooling, and line/column tracking. This is a
//! port, not a redesign — the token stream must match the C++ lexer so the two
//! can be compared fixture-by-fixture during the migration.

use std::ffi::{c_char, CString};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum TokenKind {
    End = 0,
    Identifier = 1,
    Number = 2,
    String = 3,
    Char = 4,
    InterpString = 5,
    Symbol = 6,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub text: String,
    pub line: i32,
    pub column: i32,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexError {
    pub message: String,
    pub line: i32,
    pub column: i32,
}

pub struct Lexer<'a> {
    bytes: &'a [u8],
    index: usize,
    line: i32,
    column: i32,
}

impl<'a> Lexer<'a> {
    pub fn new(source: &'a str) -> Self {
        Self {
            bytes: source.as_bytes(),
            index: 0,
            line: 1,
            column: 1,
        }
    }

    fn at_end(&self) -> bool { self.index >= self.bytes.len() }
    fn peek(&self) -> u8 { if self.at_end() { 0 } else { self.bytes[self.index] } }
    fn starts_with(&self, text: &str) -> bool {
        let bytes = text.as_bytes();
        self.index + bytes.len() <= self.bytes.len()
            && &self.bytes[self.index..self.index + bytes.len()] == bytes
    }

    fn advance(&mut self) -> u8 {
        let value = self.bytes[self.index];
        self.index += 1;
        if value == b'\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        value
    }

    fn skip_whitespace_and_comments(&mut self) -> Result<(), LexError> {
        loop {
            while !self.at_end() && self.peek().is_ascii_whitespace() {
                self.advance();
            }
            if self.starts_with("////") || self.starts_with("///") {
                self.skip_delimited_comment()?;
                continue;
            }
            if self.peek() != b'/' || self.index + 1 >= self.bytes.len()
                || self.bytes[self.index + 1] != b'/' {
                return Ok(());
            }
            while !self.at_end() && self.advance() != b'\n' {}
        }
    }

    fn skip_delimited_comment(&mut self) -> Result<(), LexError> {
        let start_line = self.line;
        let start_column = self.column;
        let delimiter = if self.starts_with("////") { 4 } else { 3 };
        for _ in 0..delimiter { self.advance(); }
        while !self.at_end() {
            if (delimiter == 4 && self.starts_with("////"))
                || (delimiter == 3 && self.starts_with("///")) {
                for _ in 0..delimiter { self.advance(); }
                return Ok(());
            }
            self.advance();
        }
        self.fail_at(
            "unterminated multiline comment; expected matching slash delimiter",
            start_line,
            start_column,
        )
    }

    fn fail_at<T>(&self, message: &str, line: i32, column: i32) -> Result<T, LexError> {
        Err(LexError {
            message: message.to_string(),
            line,
            column,
        })
    }

    fn read_string(&mut self, line: i32, column: i32) -> Result<Vec<u8>, LexError> {
        let mut value = Vec::new();
        while !self.at_end() && self.peek() != b'"' {
            if self.peek() == b'\n' {
                return self.fail_at("unterminated string", line, column);
            }
            let current = self.advance();
            if current == b'\\' {
                if self.at_end() {
                    return self.fail_at("unterminated string escape", line, column);
                }
                match self.advance() {
                    b'n' => value.push(b'\n'),
                    b'r' => value.push(b'\r'),
                    b't' => value.push(b'\t'),
                    b'\\' => value.push(b'\\'),
                    b'"' => value.push(b'"'),
                    b'e' => value.push(b'\x1b'),
                    other => {
                        return self.fail_at(
                            &format!("unknown string escape \\{}", other as char),
                            line,
                            column,
                        )
                    }
                }
            } else {
                value.push(current);
            }
        }
        if self.at_end() {
            return self.fail_at("unterminated string", line, column);
        }
        self.advance();
        Ok(value)
    }

    fn read_char(&mut self, line: i32, column: i32) -> Result<Vec<u8>, LexError> {
        if self.at_end() || self.peek() == b'\n' {
            return self.fail_at("unterminated char literal", line, column);
        }
        let mut value = Vec::new();
        let current = self.advance();
        if current == b'\\' {
            if self.at_end() {
                return self.fail_at("unterminated char escape", line, column);
            }
            match self.advance() {
                b'n' => value.push(b'\n'),
                b'r' => value.push(b'\r'),
                b't' => value.push(b'\t'),
                b'e' => value.push(b'\x1b'),
                b'\\' => value.push(b'\\'),
                b'\'' => value.push(b'\''),
                other => {
                    return self.fail_at(
                        &format!("unknown char escape \\{}", other as char),
                        line,
                        column,
                    )
                }
            }
        } else {
            value.push(current);
        }
        if self.at_end() || self.peek() != b'\'' {
            return self.fail_at("char literal must contain exactly one character", line, column);
        }
        self.advance();
        Ok(value)
    }

    fn read_raw_string(&mut self, line: i32, column: i32) -> Result<Vec<u8>, LexError> {
        let mut value = Vec::new();
        while !self.at_end() && self.peek() != b'"' {
            if self.peek() == b'\n' {
                return self.fail_at("unterminated string", line, column);
            }
            value.push(self.advance());
        }
        if self.at_end() {
            return self.fail_at("unterminated string", line, column);
        }
        self.advance();
        Ok(value)
    }

    pub fn scan(&mut self) -> Result<Vec<Token>, LexError> {
        let mut tokens = Vec::new();
        let mut paren_depth = 0i32;
        let mut interp_call = false;
        let mut pending_interp_call = false;
        while !self.at_end() {
            self.skip_whitespace_and_comments()?;
            if self.at_end() { break; }
            let line = self.line;
            let column = self.column;
            let start = self.index;
            let current = self.advance();

            if current == b'(' {
                if pending_interp_call {
                    interp_call = true;
                    pending_interp_call = false;
                    paren_depth = 1;
                } else if interp_call {
                    paren_depth += 1;
                }
            } else if current == b')' && interp_call {
                paren_depth -= 1;
                if paren_depth <= 0 {
                    interp_call = false;
                    paren_depth = 0;
                }
            }


            if current.is_ascii_alphabetic() || current == b'_' {
                let mut text = String::from(current as char);
                while !self.at_end() && (self.peek().is_ascii_alphanumeric() || self.peek() == b'_') {
                    text.push(self.advance() as char);
                }
                if text == "inter" && self.peek() == b'"' {
                    self.advance();
                    let raw = self.read_raw_string(line, column)?;
                    tokens.push(Token { kind: TokenKind::InterpString, text: String::from_utf8_lossy(&raw).into_owned(), line, column, start, end: self.index });
                } else {
                    tokens.push(Token { kind: TokenKind::Identifier, text: text.clone(), line, column, start, end: self.index });
                    if text == "printf" || text == "printlnf" {
                        let mut j = self.index;
                        while j < self.bytes.len() && self.bytes[j].is_ascii_whitespace() { j += 1; }
                        if j < self.bytes.len() && self.bytes[j] == b'(' {
                            pending_interp_call = true;
                        }
                    }
                }
                continue;
            }

            if current.is_ascii_digit() || (current == b'.' && self.peek().is_ascii_digit()) {
                let mut text = String::from(current as char);
                let mut has_dot = current == b'.';
                while !self.at_end() {
                    let next = self.peek();
                    if next.is_ascii_digit() {
                        text.push(self.advance() as char);
                    } else if next == b'.' && !has_dot && !self.starts_with("..") {
                        has_dot = true;
                        text.push(self.advance() as char);
                    } else {
                        break;
                    }
                }
                tokens.push(Token { kind: TokenKind::Number, text, line, column, start, end: self.index });
                continue;
            }

            if current == b'"' {
                if interp_call && paren_depth == 1 {
                    let raw = self.read_raw_string(line, column)?;
                    tokens.push(Token { kind: TokenKind::InterpString, text: String::from_utf8_lossy(&raw).into_owned(), line, column, start, end: self.index });
                } else {
                    let value = self.read_string(line, column)?;
                    tokens.push(Token { kind: TokenKind::String, text: String::from_utf8_lossy(&value).into_owned(), line, column, start, end: self.index });
                }
                continue;
            }

            if current == b'\'' {
                let value = self.read_char(line, column)?;
                tokens.push(Token { kind: TokenKind::Char, text: String::from_utf8_lossy(&value).into_owned(), line, column, start, end: self.index });
                continue;
            }

            let mut symbol = String::from(current as char);
            let next = self.peek();
            if current == b'!' {
                if matches!(next, b'=' | b'!' | b'&' | b'^' | b'|') {
                    symbol.push(self.advance() as char);
                    if (symbol == "!&" && self.peek() == b'&')
                        || (symbol == "!|" && self.peek() == b'|') {
                        symbol.push(self.advance() as char);
                    }
                }
            } else if (current == b'*' && next == b'*') || (current == b'/' && next == b'%') {
                symbol.push(self.advance() as char);
                if self.peek() == b'=' { symbol.push(self.advance() as char); }
            } else if (current == b'=' && next == b'=')
                || (current == b'<' && matches!(next, b'=' | b'<'))
                || (current == b'>' && matches!(next, b'=' | b'>'))
                || (current == b'&' && next == b'&')
                || (current == b'|' && next == b'|')
                || (current == b'.' && next == b'.')
                || matches!(current, b'+' | b'-' | b'*' | b'/' | b'%') && next == b'=' {
                symbol.push(self.advance() as char);
                if symbol == ".." && self.peek() == b'=' { symbol.push(self.advance() as char); }
            } else if !b"+-*/%<>=!;(),{}.[]&|^~".contains(&current) {
                return self.fail_at(&format!("unexpected character '{}'", current as char), line, column);
            }
            tokens.push(Token { kind: TokenKind::Symbol, text: symbol, line, column, start, end: self.index });
        }
        tokens.push(Token {
            kind: TokenKind::End,
            text: String::new(),
            line: self.line,
            column: self.column,
            start: self.index,
            end: self.index,
        });
        Ok(tokens)
    }
}

/// C-compatible token layout for the C++ host.
#[repr(C)]
pub struct RustToken {
    pub kind: i32,
    pub text: *const c_char,
    pub line: i32,
    pub column: i32,
    pub start: usize,
    pub end: usize,
}

/// Scan into a caller-provided array. Returns the token count, or -1 on a
/// lex error. Text pointers are owned by Rust until `lynxer_lex_free`.
///
/// # Safety
/// `source` must point to `length` readable bytes; `output` must have room
/// for `capacity` `RustToken` values.
#[no_mangle]
pub unsafe extern "C" fn lynxer_lex(
    source: *const c_char,
    length: usize,
    output: *mut RustToken,
    capacity: usize,
) -> i32 {
    if source.is_null() || output.is_null() {
        return -1;
    }
    let bytes = std::slice::from_raw_parts(source as *const u8, length);
    let Ok(text) = std::str::from_utf8(bytes) else {
        return -1;
    };
    let Ok(tokens) = Lexer::new(text).scan() else {
        return -1;
    };
    let count = tokens.len().min(capacity);
    for (index, token) in tokens.iter().take(count).enumerate() {
        let c_text = CString::new(token.text.as_bytes()).unwrap_or_default();
        *output.add(index) = RustToken {
            kind: token.kind as i32,
            text: c_text.into_raw(),
            line: token.line,
            column: token.column,
            start: token.start,
            end: token.end,
        };
    }
    tokens.len() as i32
}

/// Free the text pointers from `lynxer_lex`.
///
/// # Safety
/// `output` must be null or a pointer previously passed to `lynxer_lex`.
#[no_mangle]
pub unsafe extern "C" fn lynxer_lex_free(output: *mut RustToken, count: i32) {
    if output.is_null() {
        return;
    }
    for index in 0..count.max(0) as usize {
        let token = &mut *output.add(index);
        if !token.text.is_null() {
            drop(CString::from_raw(token.text as *mut c_char));
            token.text = std::ptr::null();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_identifiers_numbers_and_symbols() {
        let tokens = Lexer::new("fn main() { int x = 5; }").scan().unwrap();
        assert_eq!(tokens[0].kind, TokenKind::Identifier);
        assert_eq!(tokens[0].text, "fn");
        assert!(tokens.iter().any(|t| t.kind == TokenKind::Number && t.text == "5"));
        assert_eq!(tokens.last().unwrap().kind, TokenKind::End);
    }

    #[test]
    fn tracks_lines_columns_and_byte_ranges() {
        let tokens = Lexer::new("a\n  b").scan().unwrap();
        let b = tokens.iter().find(|t| t.text == "b").unwrap();
        assert_eq!(b.line, 2);
        assert_eq!(b.column, 3);
        assert_eq!(b.start, 4);
        assert_eq!(b.end, 5);
    }

    #[test]
    fn interpolates_only_print_call_strings() {
        let tokens = Lexer::new("printlnf(\"hi {x}\"); str s = \"plain\";").scan().unwrap();
        assert!(tokens.iter().any(|t| t.kind == TokenKind::InterpString && t.text == "hi {x}"));
        assert!(tokens.iter().any(|t| t.kind == TokenKind::String && t.text == "plain"));
    }

    #[test]
    fn scans_range_and_compound_operators() {
        let tokens = Lexer::new(".. ..= **= !& == ->").scan().unwrap();
        let symbols: Vec<_> = tokens.iter().filter(|t| t.kind == TokenKind::Symbol)
            .map(|t| t.text.as_str()).collect();
        assert_eq!(symbols, vec!["..", "..=", "**=", "!&", "==", "-", ">"]);
    }

    #[test]
    fn preserves_utf8_strings_and_multibyte_comments() {
        let tokens = Lexer::new("// em — dash\nstr s = \"café 日本\";").scan().unwrap();
        let value = tokens.iter().find(|t| t.kind == TokenKind::String).unwrap();
        assert_eq!(value.text, "café 日本");
    }

    #[test]
    fn reports_unterminated_string_with_location() {
        let err = Lexer::new("fn f() {\n  str s = \"oops;\n}").scan().unwrap_err();
        assert_eq!(err.line, 2);
        assert!(err.message.contains("unterminated string"));
    }
}
