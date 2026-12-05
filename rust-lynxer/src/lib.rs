//! A Rust port of the Lynxer interpreter.
//!
//! The lexer is the existing `lynxer_lexer` crate (a fixture-parity port of
//! `lynxer/lexer.cpp`); everything above it is implemented here. The port is
//! intentionally strict: syntax it does not implement fails with an explicit
//! error instead of being accepted with different semantics. See `TODO.md` in
//! this directory for the migration plan and the current coverage.

pub mod ast;
pub mod error;
pub mod interp;
pub mod ops;
pub mod parser;
pub mod types;
pub mod value;

use lynxer_lexer::Lexer;

pub use error::{render_error, render_warning, Diagnostic, Warning};

pub struct ParseReport {
    pub program: ast::Program,
    pub warnings: Vec<Warning>,
}

/// Lex and parse a program. The caller prints the warnings; a parse failure is
/// returned as a source-located diagnostic.
pub fn parse_source(source: &str) -> Result<ParseReport, Diagnostic> {
    let tokens = Lexer::new(source)
        .scan()
        .map_err(|error| Diagnostic::new(error.message, error.line, error.column))?;
    let output = parser::Parser::new(tokens).parse()?;
    Ok(ParseReport {
        program: output.program,
        warnings: output.warnings,
    })
}

/// Run an already-parsed program, using stdin/stdout like the C++ interpreter.
pub fn execute_program(program: &ast::Program) -> Result<(), Diagnostic> {
    interp::Interpreter::new(program).run()
}

/// Lex, parse and run a program. Warnings collected by the parser are returned
/// only when the program runs successfully; callers that need them earlier
/// should use [`parse_source`] and [`execute_program`].
pub fn execute_source(source: &str) -> Result<Vec<Warning>, Diagnostic> {
    let report = parse_source(source)?;
    execute_program(&report.program)?;
    Ok(report.warnings)
}
