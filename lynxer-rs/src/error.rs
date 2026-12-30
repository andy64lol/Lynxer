//! Diagnostics for the Rust port.
//!
//! The message text is the interface: `code_name` derives the stable
//! diagnostic name from the message exactly like `lynxer/error.hpp`, and
//! `le_code` resolves that name to its LE number from `lynxer/errorcodes.txt`.
//! The C++ interpreter keeps that table generated; reading the same file keeps
//! both implementations honest without a second copy.

/// Colour policy shared by the C++ and Rust shells.
///
/// Colours are only emitted for an interactive terminal, or when explicitly
/// forced with `FORCE_COLOR`/`CLICOLOR_FORCE`/`LYNXER_COLOR=always`.
/// `NO_COLOR` or `LYNXER_COLOR=never` disables them. Harnesses pipe both
/// streams, so their byte-for-byte comparisons stay plain.
fn tty(fd: i32) -> bool {
    #[cfg(unix)]
    {
        // libc is the portable baseline; nix and rustix provide safe wrappers
        // over the same query and keep the dependencies honest on POSIX.
        let baseline = unsafe { libc::isatty(fd) } == 1;
        let borrowed = unsafe { std::os::fd::BorrowedFd::borrow_raw(fd) };
        let via_nix = nix::unistd::isatty(borrowed).unwrap_or(false);
        baseline || via_nix || rustix::termios::isatty(borrowed)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{
            GetConsoleMode, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
        };
        let handle = unsafe {
            GetStdHandle(if fd == 1 {
                STD_OUTPUT_HANDLE
            } else {
                STD_ERROR_HANDLE
            })
        };
        let mut mode = 0u32;
        unsafe { GetConsoleMode(handle, &mut mode) != 0 }
    }
}

fn color_for(fd: i32) -> bool {
    let env = |name: &str| std::env::var_os(name);
    if env("NO_COLOR").is_some() {
        return false;
    }
    if let Some(mode) = env("LYNXER_COLOR") {
        match mode.to_string_lossy().as_ref() {
            "always" => return true,
            "never" => return false,
            _ => {}
        }
    }
    if let Some(force) = env("FORCE_COLOR").or_else(|| env("CLICOLOR_FORCE")) {
        if !matches!(force.to_string_lossy().as_ref(), "0" | "false" | "") {
            return true;
        }
    }
    tty(fd)
}

/// Whether diagnostics (stderr) should carry ANSI colours.
pub fn stderr_color() -> bool {
    color_for(2)
}

/// Whether status output (stdout) should carry ANSI colours.
pub fn stdout_color() -> bool {
    color_for(1)
}

pub fn paint(text: &str, sgr: &str, enabled: bool) -> String {
    if enabled {
        format!("\x1b[{sgr}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

/// Stable diagnostic names, in LE order. Indexed by line number.
const ERROR_CODE_TABLE: &str = include_str!("../../lynxer/errorcodes.txt");

#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub message: String,
    pub line: i32,
    pub column: i32,
    /// An explicit diagnostic name, used by `raise()` (`userRaised`) and other
    /// places where the C++ build constructs a `SourceError` with a code the
    /// message alone would not map to.
    pub code: Option<String>,
    pub source_name: Option<String>,
    pub source_text: Option<String>,
    /// Set when execution stopped because the host requested a process exit.
    /// The CLI uses this to return the requested status without printing a
    /// diagnostic, mirroring the C++ `ExitControl` path.
    pub exit_code: Option<i32>,
}

impl Diagnostic {
    pub fn new(message: impl Into<String>, line: i32, column: i32) -> Self {
        Self {
            message: message.into(),
            line,
            column,
            code: None,
            source_name: None,
            source_text: None,
            exit_code: None,
        }
    }

    pub fn with_exit_code(mut self, code: i32) -> Self {
        self.exit_code = Some(code);
        self
    }

    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    pub fn with_source(mut self, name: impl Into<String>, text: impl Into<String>) -> Self {
        self.source_name = Some(name.into());
        self.source_text = Some(text.into());
        self
    }

    pub fn code(&self) -> String {
        self.code
            .clone()
            .unwrap_or_else(|| code_name(&self.message))
    }
}

#[derive(Debug, Clone)]
pub struct Warning {
    pub message: String,
    pub line: i32,
    pub column: i32,
}

impl Warning {
    pub fn new(message: impl Into<String>, line: i32, column: i32) -> Self {
        Self {
            message: message.into(),
            line,
            column,
        }
    }

    pub fn code(&self) -> String {
        code_name(&self.message)
    }
}

/// "LE055 valueTypeMismatch": the spelling every diagnostic is printed with.
/// Custom/user codes (e.g. GE001) are displayed as-is; unknown fallback names keep LE000.
pub fn display_code(name: &str) -> String {
    let mapped = le_code(name);
    if mapped == "LE000" && name != "LE000" {
        let is_user_code = !name.is_empty() && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
        if is_user_code {
            return name.to_string();
        }
        return format!("LE000 {}", name);
    }
    format!("{} {}", mapped, name)
}

/// `namedCodeFor`: accept either the name or its LE/LW number, so
/// `catch (LE009)` and `catch (divisionByZero)` are the same handler.
pub fn named_code_for(code: &str) -> String {
    if let Some(digits) = code.strip_prefix("LE").or_else(|| code.strip_prefix("LW")) {
        if digits.len() == 3 && digits.chars().all(|character| character.is_ascii_digit()) {
            // numeric lookup by scanning the table for matching display code
            let target = code.trim().to_string();
            for name in ERROR_CODE_TABLE.lines() {
                let name = name.trim();
                if !name.is_empty() && le_code(name) == target {
                    return name.to_string();
                }
            }
        }
    }
    code.to_string()
}

fn is_warning_name(name: &str) -> bool {
    if name.starts_with("deprecated") || name == "setupFunctionMissing" {
        return true;
    }
    if name.starts_with("lint") {
        return name != "lintTypeMismatch";
    }
    false
}

/// The LE/LW number for a diagnostic name, or LE000 when the name has no entry.
pub fn le_code(name: &str) -> String {
    let mut w = 0usize;
    let mut e = 0usize;
    for line in ERROR_CODE_TABLE.lines() {
        let n = line.trim();
        if n.is_empty() { continue; }
        if is_warning_name(n) { w += 1; } else { e += 1; }
        if n == name {
            if is_warning_name(n) { return format!("LW{:03}", w); }
            return format!("LE{:03}", e);
        }
    }
    "LE000".to_string()
}

/// Port of `diagnosticCodeForMessage`. The order of the prefix checks matches
/// the C++ table; the fallback camel-cases the message the same way so an
/// unmapped message still receives the same name (usually resolving to LE000,
/// exactly as the C++ build does).
pub fn code_name(message: &str) -> String {
    let starts = |prefix: &str| message.starts_with(prefix);
    let has = |needle: &str| message.contains(needle);

    if starts("winAPI handle invalid") {
        return "winApiHandleInvalid".to_string();
    }
    if starts("winAPI test failed") {
        return "winApiTestFailed".to_string();
    }
    if starts("winAPI operation timed out") {
        return "winApiTimeout".to_string();
    }
    if starts("winAPI functions require a Windows runtime") {
        return "winApiUnavailable".to_string();
    }
    if starts("unknown winAPI function '") {
        return "winApiFunctionUnknown".to_string();
    }
    if starts("only available on Windows") {
        return "winApiHostOnly".to_string();
    }
    if starts("winAPI.") && has("() failed: ") {
        return "winApiCallFailed".to_string();
    }
    if starts("unterminated string escape") {
        return "stringEscapeUnterminated".to_string();
    }
    if starts("unterminated string") {
        return "stringUnterminated".to_string();
    }
    if starts("unknown string escape") {
        return "stringEscapeCharacterUnknown".to_string();
    }
    if starts("unterminated char escape") {
        return "charEscapeUnterminated".to_string();
    }
    if starts("unterminated char literal") {
        return "charUnterminated".to_string();
    }
    if starts("unknown char escape") {
        return "charEscapeCharacterUnknown".to_string();
    }
    if starts("char literal must contain") {
        return "charLengthInvalid".to_string();
    }
    if starts("unterminated multiline comment") {
        return "commentMultilineUnterminated".to_string();
    }
    if starts("expected parameter") {
        return "parameterExpected".to_string();
    }
    if starts("division by zero") {
        return "divisionByZero".to_string();
    }
    if starts("numeric value required") {
        return "numericValueExpected".to_string();
    }
    if starts("unary '-' requires a number") {
        return "unaryNumberRequired".to_string();
    }
    if starts("value of type") && has(" has no method ") {
        return "methodUnknown".to_string();
    }
    if starts("value of type") && has(" has no field ") {
        return "fieldUnknown".to_string();
    }
    if starts("unknown variable") {
        return "variableUnknown".to_string();
    }
    if starts("unknown function") {
        return "functionUnknown".to_string();
    }
    if starts("unknown type") {
        return "typeUnknown".to_string();
    }
    if starts("unknown class") {
        return "classUnknown".to_string();
    }
    if starts("unknown macro") {
        return "macroUnknown".to_string();
    }
    if starts("module '") && has(" was not found") {
        return "moduleNotFound".to_string();
    }
    if has("could not load native module") {
        return "nativeModuleLoadFailed".to_string();
    }
    if starts("expected ") {
        return "parserExpected".to_string();
    }
    if starts("unexpected character") {
        return "characterUnexpected".to_string();
    }
    if starts("duplicate function") {
        return "functionDuplicated".to_string();
    }
    if starts("duplicate named type") {
        return "typeDuplicated".to_string();
    }
    if starts("integer literal") {
        return "integerLiteralOutOfRange".to_string();
    }
    if starts("value cannot be assigned") {
        return "valueTypeMismatch".to_string();
    }
    if starts("unsupported binary operator") {
        return "binaryOperatorUnsupported".to_string();
    }
    if starts("unsupported unary operator") {
        return "unaryOperatorUnsupported".to_string();
    }
    if starts("for range step must not be zero") {
        return "rangeStepZero".to_string();
    }
    if starts("for range bounds and step") {
        return "rangeTypeInvalid".to_string();
    }
    if starts("iterate() count") {
        return "iterateCountInvalid".to_string();
    }
    if starts("value is not a function") {
        return "valueNotCallable".to_string();
    }
    if starts("program must define fn main") {
        return "mainFunctionMissing".to_string();
    }
    if starts("setup() is optional") {
        return "setupFunctionMissing".to_string();
    }
    if starts("'class' declarations are deprecated") {
        return "deprecatedClassDeclaration".to_string();
    }
    if has("function declarations are deprecated") {
        return "deprecatedFunctionDeclaration".to_string();
    }
    if has("'global.' prefix is deprecated") || has("'global.' prefix is no longer supported") {
        return "deprecatedGlobalPrefix".to_string();
    }
    if has(" is deprecated; use ") {
        return "deprecatedOperator".to_string();
    }
    if has("unused parameter") {
        return "lintUnusedParameter".to_string();
    }
    if has("unused variable") {
        return "lintUnusedVariable".to_string();
    }
    if message == "unreachable statement" {
        return "lintUnreachableStatement".to_string();
    }
    if has("converts '") {
        return "lintConversionMayLoseInformation".to_string();
    }
    if has("cannot be assigned to '") {
        return "lintTypeMismatch".to_string();
    }
    if starts("cannot access field of none") {
        return "fieldAccessOnNone".to_string();
    }
    if has(" has no field ") || has(" has no field or method ") {
        return "fieldUnknown".to_string();
    }
    if starts("unknown ") {
        return "nameUnknown".to_string();
    }
    if starts("duplicate ") {
        return "nameDuplicated".to_string();
    }
    camel_code(message)
}

fn camel_code(message: &str) -> String {
    let mut code = String::new();
    let mut capitalize = false;
    let mut in_quoted_text = false;
    let mut quote = '\0';
    for character in message.chars() {
        if in_quoted_text {
            if character == quote {
                in_quoted_text = false;
                capitalize = true;
            }
            continue;
        }
        if character == '\'' || character == '"' {
            in_quoted_text = true;
            quote = character;
            capitalize = true;
            continue;
        }
        if character.is_ascii_digit() {
            capitalize = true;
            continue;
        }
        if character.is_ascii_alphabetic() {
            if code.is_empty() {
                code.push(character.to_ascii_lowercase());
            } else if capitalize {
                code.push(character.to_ascii_uppercase());
            } else {
                code.push(character);
            }
            capitalize = false;
        } else {
            capitalize = true;
        }
    }
    if code.is_empty() {
        "runtimeError".to_string()
    } else {
        code
    }
}

/// `sourceErrorTip` from the C++ shell: an optional "help:" line appended to
/// source errors. The checks and their order match the C++ function.
pub fn source_error_tip(message: &str) -> Option<&'static str> {
    if message.starts_with("unknown variable ") {
        return Some("Check the spelling and make sure the variable is declared in this scope before it is used.");
    }
    if message.starts_with("unknown function ") {
        return Some(
            "Check the function name and confirm its module is imported, if it is not a builtin.",
        );
    }
    if message.starts_with("unknown class ") || message.starts_with("unknown type ") {
        return Some("Check the name's spelling and make sure the declaration or module that defines it is in scope.");
    }
    if message.starts_with("unknown macro ") {
        return Some("Check the macro name and import the file that declares it. Macro calls must include '!'.");
    }
    if message.starts_with("module '") && message.contains(" was not found") {
        return Some("Check the module path and extension, then verify the file is in the current directory or Lynxer's module search path.");
    }
    if message.contains("winAPI") || message.contains("Windows runtime") {
        return Some("Check that this program runs on Windows and imports the winAPI module for the host architecture.");
    }
    if message.contains("division by zero") {
        return Some("Check the divisor before dividing; use a condition or try/catch if zero is a valid input.");
    }
    if message.starts_with("expected ") || message.contains("expected") {
        return Some("Check the nearby syntax, especially matching parentheses, braces, quotes, and statement terminators.");
    }
    if message.contains("expects ") || message.contains("argument") {
        return Some("Compare the call with the function signature and check each argument's type and order.");
    }
    if message.contains("requires ") || message.contains(" must be ") {
        return Some("Check the value types and constraints required by this operation.");
    }
    None
}

/// `lynxer: <file>:<line>:<col>: [LE### name] message` plus the source line and
/// caret, matching `formatSourceError` in the C++ shell.
pub fn render_error(display: &str, source: &str, error: &Diagnostic) -> String {
    let display = error.source_name.as_deref().unwrap_or(display);
    let source = error.source_text.as_deref().unwrap_or(source);
    let color = stderr_color();
    let prefix = paint("lynxer:", "1;31", color);
    let code = format!("[{}]", paint(&display_code(&error.code()), "36", color));
    let mut message = format!(
        "{prefix} {}:{}:{}: {code} {}",
        display, error.line, error.column, error.message
    );
    let tip = source_error_tip(&error.message);
    if error.line <= 0 || error.column <= 0 {
        if let Some(tip) = tip {
            let tip = paint(&format!("help: {tip}"), "36", color);
            message.push_str(&format!("\n{tip}"));
        }
        return message;
    }
    let Some(line_text) = source.lines().nth((error.line - 1) as usize) else {
        if let Some(tip) = tip {
            let tip = paint(&format!("help: {tip}"), "36", color);
            message.push_str(&format!("\n{tip}"));
        }
        return message;
    };
    let line_text = line_text.strip_suffix('\r').unwrap_or(line_text);
    let mut caret = String::new();
    let bytes = line_text.as_bytes();
    for column in 1..error.column {
        let width = if bytes.get((column - 1) as usize) == Some(&b'\t') {
            4
        } else {
            1
        };
        caret.push_str(&" ".repeat(width));
    }
    let marker = paint("^", "1;31", color);
    message.push_str(&format!(
        "\n  |\n{} | {}\n  | {}{}",
        error.line, line_text, caret, marker
    ));
    if let Some(tip) = tip {
        let tip = paint(&format!("help: {tip}"), "36", color);
        message.push_str(&format!("\n{tip}"));
    }
    message
}

/// `<file>:<line>:<col>: warning[LW### name]: message`, the parser-warning
/// format used by `Parser::warn` in the C++ build.
pub fn render_warning(display: &str, warning: &Warning) -> String {
    let color = stderr_color();
    let label = paint(
        &format!("warning[{}]", display_code(&warning.code())),
        "33",
        color,
    );
    format!(
        "{}:{}:{}: {label}: {}",
        display, warning.line, warning.column, warning.message
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_names_resolve_to_codes() {
        assert_eq!(le_code("variableUnknown"), "LE056");
        assert_eq!(le_code("divisionByZero"), "LE009");
        assert_eq!(le_code("notACode"), "LE000");
        assert_eq!(display_code("valueTypeMismatch"), "LE055 valueTypeMismatch");
    }

    #[test]
    fn message_prefixes_map_like_the_cpp_table() {
        assert_eq!(code_name("unknown variable 'x'"), "variableUnknown");
        assert_eq!(code_name("expected ')' after expression"), "parserExpected");
        assert_eq!(code_name("division by zero"), "divisionByZero");
        assert_eq!(
            code_name("'class' declarations are deprecated; use 'template'"),
            "deprecatedClassDeclaration"
        );
        assert_eq!(
            code_name("value 200 is out of range for type 'int8'"),
            "valueIsOutOfRangeForType"
        );
    }

    #[test]
    fn le_numbers_normalise_to_names_for_catch() {
        assert_eq!(named_code_for("LE009"), "divisionByZero");
        assert_eq!(named_code_for("divisionByZero"), "divisionByZero");
        assert_eq!(named_code_for("LE999"), "LE999");
    }

    #[test]
    fn fallback_camel_cases_like_cpp() {
        assert_eq!(
            code_name("numeric operands required for '+'"),
            "numericOperandsRequiredFor"
        );
    }
}
