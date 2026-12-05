//! Recursive-descent parser. The grammar and precedence chain follow
//! `lynxer/parser.cpp` exactly for the supported subset; unsupported syntax is
//! reported as an explicit "not implemented" error instead of being accepted
//! with different semantics.

use std::collections::{HashMap, HashSet};

use lynxer_lexer::{Token, TokenKind};

use crate::ast::{
    CatchClause, CatchSelector, Expression, Function, InterpPart, Parameter, Program, Statement,
    StatementKind, SwitchCase,
};
use crate::error::{named_code_for, Diagnostic, Warning};

const SCALAR_TYPES: &[&str] = &[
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
];

#[derive(Debug)]
pub struct ParseOutput {
    pub program: Program,
    pub warnings: Vec<Warning>,
}

pub struct Parser {
    tokens: Vec<Token>,
    index: usize,
    warnings: Vec<Warning>,
    loop_depth: i32,
}

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Self {
            tokens,
            index: 0,
            warnings: Vec::new(),
            loop_depth: 0,
        }
    }

    pub fn parse(mut self) -> Result<ParseOutput, Diagnostic> {
        let mut functions: HashMap<String, Function> = HashMap::new();
        while self.current().kind != TokenKind::End {
            let start = self.current().clone();
            let keyword = start.text.clone();
            if matches!(keyword.as_str(), "fn" | "func" | "global")
                && self.peek(1).kind == TokenKind::Identifier
                && self.peek(2).text == "("
            {
                let function = self.parse_function(&keyword)?;
                if functions.contains_key(&function.name) {
                    return Err(Diagnostic::new(
                        format!("duplicate function '{}'", function.name),
                        function.line,
                        function.column,
                    ));
                }
                functions.insert(function.name.clone(), function);
                continue;
            }
            if matches!(
                keyword.as_str(),
                "struct" | "template" | "class" | "enum" | "export"
            ) {
                return Err(self.fail(format!(
                    "the Rust port does not implement top-level '{keyword}' declarations yet; see rust-lynxer/TODO.md"
                )));
            }
            return Err(self.fail("expected top-level function declaration"));
        }

        if !functions.contains_key("setup") {
            self.warnings.push(Warning::new(
                "setup() is optional; no setup() function was declared",
                self.current().line,
                self.current().column,
            ));
        }
        if !functions.contains_key("main") {
            return Err(self.fail("program must define fn main()"));
        }
        Ok(ParseOutput {
            program: Program { functions },
            warnings: self.warnings,
        })
    }

    // --- tokens ---------------------------------------------------------------

    fn current(&self) -> &Token {
        &self.tokens[self.index.min(self.tokens.len() - 1)]
    }

    fn peek(&self, offset: usize) -> &Token {
        &self.tokens[(self.index + offset).min(self.tokens.len() - 1)]
    }

    fn previous(&self) -> &Token {
        &self.tokens[self.index - 1]
    }

    fn advance(&mut self) -> Token {
        let token = self.current().clone();
        if token.kind != TokenKind::End {
            self.index += 1;
        }
        token
    }

    fn check_symbol(&self, text: &str) -> bool {
        self.current().kind == TokenKind::Symbol && self.current().text == text
    }

    fn check_keyword(&self, text: &str) -> bool {
        self.current().kind == TokenKind::Identifier && self.current().text == text
    }

    fn match_symbol(&mut self, text: &str) -> bool {
        if self.check_symbol(text) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn match_keyword(&mut self, text: &str) -> bool {
        if self.check_keyword(text) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect_symbol(&mut self, text: &str, message: &str) -> Result<Token, Diagnostic> {
        if !self.check_symbol(text) {
            return Err(Diagnostic::new(
                message,
                self.current().line,
                self.current().column,
            ));
        }
        Ok(self.advance())
    }

    fn expect_identifier(&mut self, message: &str) -> Result<Token, Diagnostic> {
        if self.current().kind != TokenKind::Identifier {
            return Err(Diagnostic::new(
                message,
                self.current().line,
                self.current().column,
            ));
        }
        Ok(self.advance())
    }

    fn fail(&self, message: impl Into<String>) -> Diagnostic {
        Diagnostic::new(message, self.current().line, self.current().column)
    }

    fn fail_at(&self, message: impl Into<String>, token: &Token) -> Diagnostic {
        Diagnostic::new(message, token.line, token.column)
    }

    fn is_type_name(&self, token: &Token) -> bool {
        token.kind == TokenKind::Identifier && SCALAR_TYPES.contains(&token.text.as_str())
    }

    fn is_declaration_start(&self) -> bool {
        self.is_type_name(self.current())
            && self.peek(1).kind == TokenKind::Identifier
            && self.peek(2).text == "="
    }

    fn looks_like_call(&self) -> bool {
        if self.current().kind != TokenKind::Identifier {
            return false;
        }
        if self.peek(1).text == "(" {
            return true;
        }
        if self.peek(1).text != "." {
            return false;
        }
        let mut offset = 1;
        while self.peek(offset).text == "." && self.peek(offset + 1).kind == TokenKind::Identifier {
            offset += 2;
        }
        self.peek(offset).text == "("
    }

    // --- declarations ---------------------------------------------------------

    fn parse_function(&mut self, keyword: &str) -> Result<Function, Diagnostic> {
        let keyword_token = self.advance();
        if keyword != "fn" {
            self.warnings.push(Warning::new(
                format!("'{keyword}' function declarations are deprecated; use 'fn'"),
                keyword_token.line,
                keyword_token.column,
            ));
        }
        let name = self.expect_identifier("expected function name")?;
        self.expect_symbol("(", "expected '(' after function name")?;
        let parameters = self.parse_parameters()?;
        let return_type = if self.match_symbol("-") {
            self.expect_symbol(">", "expected '>' after '-' in return type")?;
            Some(self.parse_type_name("expected return type after '->'")?)
        } else if self.match_symbol(":") {
            Some(self.parse_type_name("expected return type after ':'")?)
        } else {
            None
        };
        let statements = self.parse_block("function body")?;
        Ok(Function {
            name: name.text,
            parameters,
            return_type,
            statements,
            line: name.line,
            column: name.column,
        })
    }

    fn parse_parameters(&mut self) -> Result<Vec<Parameter>, Diagnostic> {
        let mut parameters = Vec::new();
        let mut names: HashSet<String> = HashSet::new();
        let mut saw_default = false;
        if !self.check_symbol(")") {
            loop {
                let mut type_name = String::from("any");
                if self.is_type_name(self.current()) && self.peek(1).kind == TokenKind::Identifier {
                    type_name = self.advance().text;
                }
                let name = self.expect_identifier("expected parameter name")?;
                if !names.insert(name.text.clone()) {
                    return Err(
                        self.fail_at(format!("duplicate parameter name '{}'", name.text), &name)
                    );
                }
                let default = if self.match_symbol("=") {
                    saw_default = true;
                    Some(self.parse_expression()?)
                } else {
                    if saw_default {
                        return Err(self.fail_at(
                            "required parameters cannot follow a parameter with a default value",
                            &name,
                        ));
                    }
                    None
                };
                parameters.push(Parameter {
                    type_name,
                    name: name.text,
                    default,
                });
                if !self.match_symbol(",") {
                    break;
                }
                if self.check_symbol(")") {
                    return Err(self.fail("expected parameter after ','"));
                }
            }
        }
        self.expect_symbol(")", "expected ')' after parameters")?;
        Ok(parameters)
    }

    fn parse_type_name(&mut self, message: &str) -> Result<String, Diagnostic> {
        Ok(self.expect_identifier(message)?.text)
    }

    fn parse_block(&mut self, description: &str) -> Result<Vec<Statement>, Diagnostic> {
        self.expect_symbol("{", &format!("expected '{{' before {description}"))?;
        let mut statements = Vec::new();
        while !self.check_symbol("}") {
            if self.current().kind == TokenKind::End {
                return Err(self.fail(format!("unterminated {description}")));
            }
            statements.push(self.parse_statement()?);
        }
        self.expect_symbol("}", &format!("expected '}}' after {description}"))?;
        Ok(statements)
    }

    fn parse_loop_block(&mut self, description: &str) -> Result<Vec<Statement>, Diagnostic> {
        self.loop_depth += 1;
        let statements = self.parse_block(description);
        self.loop_depth -= 1;
        statements
    }

    // --- statements -----------------------------------------------------------

    fn parse_statement(&mut self) -> Result<Statement, Diagnostic> {
        let start = self.current().clone();
        let text = start.text.clone();
        match text.as_str() {
            "const" => {
                self.advance();
                return self.parse_declaration(true);
            }
            "return" => {
                self.advance();
                let value = if self.check_symbol(";") {
                    None
                } else {
                    Some(self.parse_expression()?)
                };
                self.expect_symbol(";", "expected ';' after return")?;
                return Ok(Statement {
                    kind: StatementKind::Return(value),
                    line: start.line,
                    column: start.column,
                });
            }
            "if" => return self.parse_if(),
            "while" => return self.parse_while(),
            "for" => return self.parse_for(),
            "doWhile" => return self.parse_do_while(),
            "iterate" => return self.parse_iterate(),
            "forever" => return self.parse_forever(),
            "switch" => return self.parse_switch(),
            "try" => return self.parse_try(),
            "break" | "continue" | "restart" => {
                self.advance();
                if self.loop_depth == 0 {
                    return Err(
                        self.fail_at(format!("'{text}' is only valid inside a loop"), &start)
                    );
                }
                self.expect_symbol(";", &format!("expected ';' after '{text}'"))?;
                let kind = if text == "break" {
                    StatementKind::Break
                } else {
                    StatementKind::Continue
                };
                return Ok(Statement {
                    kind,
                    line: start.line,
                    column: start.column,
                });
            }
            "exec" | "import" | "importAs" | "importAll" | "shared" | "codeblock" | "build"
            | "super" | "fn" | "func" | "global" | "local" | "lambda" | "async" | "await" => {
                return Err(self.fail_at(
                    format!("the Rust port does not implement '{text}' statements yet; see rust-lynxer/TODO.md"),
                    &start,
                ));
            }
            _ => {}
        }

        if self.is_declaration_start() {
            return self.parse_declaration(false);
        }
        if self.looks_like_call() {
            let expression = self.parse_expression()?;
            if !matches!(expression, Expression::Call { .. }) {
                return Err(self.fail("expected assignment or call"));
            }
            self.expect_symbol(";", "expected ';' after call")?;
            return Ok(Statement {
                kind: StatementKind::Expression(expression),
                line: start.line,
                column: start.column,
            });
        }
        self.parse_assignment(&start)
    }

    fn parse_declaration(&mut self, constant: bool) -> Result<Statement, Diagnostic> {
        let type_token = self.advance();
        let name = self.expect_identifier("expected variable name")?;
        self.expect_symbol("=", "expected '=' in declaration")?;
        let value = self.parse_expression()?;
        self.expect_symbol(";", "expected ';' after declaration")?;
        Ok(Statement {
            kind: StatementKind::Declare {
                type_name: type_token.text,
                name: name.text,
                value,
                constant,
            },
            line: type_token.line,
            column: type_token.column,
        })
    }

    fn parse_assignment(&mut self, start: &Token) -> Result<Statement, Diagnostic> {
        let name = self.expect_identifier("expected a declaration, assignment, or print call")?;
        if self.check_symbol(".") {
            return Err(self.fail(
                "member assignment is not implemented in the Rust port yet; see rust-lynxer/TODO.md",
            ));
        }
        let assignment_operators = ["=", "+=", "-=", "*=", "/=", "%=", "**=", "/%="];
        if !assignment_operators.contains(&self.current().text.as_str()) {
            return Err(self.fail("expected assignment or call"));
        }
        let operation = self.advance().text;
        let value = self.parse_expression()?;
        self.expect_symbol(";", "expected ';' after assignment")?;
        let value = if operation == "=" {
            value
        } else {
            let binary = compound_operator(&operation).ok_or_else(|| {
                self.fail(format!(
                    "unsupported compound assignment operator '{operation}'"
                ))
            })?;
            Expression::Binary {
                operation: binary.to_string(),
                left: Box::new(Expression::Variable {
                    name: name.text.clone(),
                    line: name.line,
                    column: name.column,
                }),
                right: Box::new(value),
                line: start.line,
                column: start.column,
            }
        };
        Ok(Statement {
            kind: StatementKind::Assign {
                name: name.text,
                value,
            },
            line: name.line,
            column: name.column,
        })
    }

    fn parse_if(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance();
        self.expect_symbol("(", "expected '(' after 'if'")?;
        let condition = self.parse_expression()?;
        self.expect_symbol(")", "expected ')' after condition")?;
        let then_body = self.parse_block("if body")?;
        let mut branches = vec![(condition, then_body)];
        while self.match_keyword("elif") {
            self.expect_symbol("(", "expected '(' after 'elif'")?;
            let condition = self.parse_expression()?;
            self.expect_symbol(")", "expected ')' after 'elif' condition")?;
            branches.push((condition, self.parse_block("elif body")?));
        }
        let else_body = if self.match_keyword("else") {
            if self.check_keyword("if") {
                Some(vec![self.parse_if()?])
            } else {
                Some(self.parse_block("else body")?)
            }
        } else {
            None
        };
        Ok(Statement {
            kind: StatementKind::If {
                branches,
                else_body,
            },
            line: keyword.line,
            column: keyword.column,
        })
    }

    fn parse_while(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance();
        self.expect_symbol("(", "expected '(' after 'while'")?;
        let condition = self.parse_expression()?;
        self.expect_symbol(")", "expected ')' after condition")?;
        let body = self.parse_loop_block("while body")?;
        Ok(Statement {
            kind: StatementKind::While { condition, body },
            line: keyword.line,
            column: keyword.column,
        })
    }

    fn parse_for(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance();
        self.expect_symbol("(", "expected '(' after 'for'")?;
        if self.header_has_range() {
            let mut type_name = String::from("int");
            if self.is_type_name(self.current()) && self.peek(1).kind == TokenKind::Identifier {
                type_name = self.advance().text;
            }
            let name = self.expect_identifier("expected loop variable name")?;
            self.expect_symbol("=", "expected '=' in for range")?;
            let start = self.parse_expression()?;
            let inclusive = if self.match_symbol("..=") {
                true
            } else if self.match_symbol("..") {
                false
            } else {
                return Err(self.fail("expected '..' or '..=' in for range"));
            };
            let end = self.parse_expression()?;
            let step = if self.match_symbol("..") {
                Some(self.parse_expression()?)
            } else {
                None
            };
            self.expect_symbol(")", "expected ')' after for range")?;
            let body = self.parse_loop_block("for body")?;
            return Ok(Statement {
                kind: StatementKind::RangeFor {
                    type_name,
                    name: name.text,
                    start,
                    end,
                    inclusive,
                    step,
                    body,
                },
                line: name.line,
                column: name.column,
            });
        }

        let init_start = self.current().clone();
        let mut init_name = String::new();
        if matches!(
            init_start.text.as_str(),
            "int" | "float" | "str" | "bool" | "any" | "list" | "tuple"
        ) {
            init_name = self.peek(1).text.clone();
        } else if init_start.kind == TokenKind::Identifier {
            init_name = init_start.text.clone();
        }
        if init_name.is_empty() {
            return Err(self.fail_at("expected for-loop initializer", &init_start));
        }
        let initializer = self.parse_simple_statement(true)?;
        let condition = self.parse_expression()?;
        let mut update = None;
        if self.match_symbol(";") {
            if !self.check_symbol(")") {
                update = Some(self.parse_simple_statement(false)?);
            }
        } else if !self.check_symbol(")") {
            return Err(self.fail("expected ';' or ')' after for condition"));
        }
        let update = update.unwrap_or_else(|| Statement {
            kind: StatementKind::Assign {
                name: init_name.clone(),
                value: Expression::Binary {
                    operation: "+".to_string(),
                    left: Box::new(Expression::Variable {
                        name: init_name,
                        line: init_start.line,
                        column: init_start.column,
                    }),
                    right: Box::new(Expression::Int(1)),
                    line: init_start.line,
                    column: init_start.column,
                },
            },
            line: init_start.line,
            column: init_start.column,
        });
        self.expect_symbol(")", "expected ')' after for clauses")?;
        let body = self.parse_loop_block("for body")?;
        Ok(Statement {
            kind: StatementKind::For {
                initializer: Box::new(initializer),
                condition,
                update: Box::new(update),
                body,
            },
            line: keyword.line,
            column: keyword.column,
        })
    }

    fn header_has_range(&self) -> bool {
        let mut depth = 0;
        for token in &self.tokens[self.index..] {
            if token.kind == TokenKind::End {
                break;
            }
            match token.text.as_str() {
                "(" => {
                    depth += 1;
                    continue;
                }
                ")" => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    continue;
                }
                ".." | "..=" if depth == 0 => return true,
                _ => {}
            }
        }
        false
    }

    fn parse_do_while(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance();
        self.expect_symbol("(", "expected '(' after 'doWhile'")?;
        let condition = if self.check_symbol(")") {
            None
        } else {
            Some(self.parse_expression()?)
        };
        self.expect_symbol(")", "expected ')' after doWhile condition")?;
        let body = self.parse_loop_block("doWhile body")?;
        Ok(Statement {
            kind: StatementKind::DoWhile { condition, body },
            line: keyword.line,
            column: keyword.column,
        })
    }

    fn parse_iterate(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance();
        self.expect_symbol("(", "expected '(' after 'iterate'")?;
        let count = self.parse_expression()?;
        self.expect_symbol(")", "expected ')' after iterate count")?;
        let body = self.parse_loop_block("iterate body")?;
        Ok(Statement {
            kind: StatementKind::Iterate { count, body },
            line: keyword.line,
            column: keyword.column,
        })
    }

    fn parse_forever(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance();
        self.expect_symbol("(", "expected '(' after 'forever'")?;
        self.expect_symbol(")", "forever() does not accept arguments")?;
        let body = self.parse_loop_block("forever body")?;
        Ok(Statement {
            kind: StatementKind::Forever { body },
            line: keyword.line,
            column: keyword.column,
        })
    }

    fn parse_switch(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance();
        self.expect_symbol("(", "expected '(' after 'switch'")?;
        let value = self.parse_expression()?;
        self.expect_symbol(")", "expected ')' after switch value")?;
        self.expect_symbol("{", "expected '{' before switch cases")?;
        let mut cases = Vec::new();
        let mut saw_default = false;
        while !self.check_symbol("}") {
            if self.current().kind == TokenKind::End {
                return Err(self.fail("expected 'case' or 'default' in switch"));
            }
            if self.match_keyword("case") {
                self.expect_symbol("(", "expected '(' after 'case'")?;
                let pattern = self.parse_expression()?;
                self.expect_symbol(")", "expected ')' after case pattern")?;
                let body = self.parse_block("case body")?;
                cases.push(SwitchCase {
                    pattern: Some(pattern),
                    body,
                });
                continue;
            }
            if self.check_keyword("default") {
                let default_token = self.advance();
                if saw_default {
                    return Err(
                        self.fail_at("switch may contain only one default case", &default_token)
                    );
                }
                saw_default = true;
                self.expect_symbol("(", "expected '(' after 'default'")?;
                self.expect_symbol(")", "expected ')' after 'default'")?;
                let body = self.parse_block("default body")?;
                cases.push(SwitchCase {
                    pattern: None,
                    body,
                });
                continue;
            }
            return Err(self.fail("expected 'case' or 'default' in switch"));
        }
        self.expect_symbol("}", "expected '}' after switch")?;
        Ok(Statement {
            kind: StatementKind::Switch { value, cases },
            line: keyword.line,
            column: keyword.column,
        })
    }

    fn parse_try(&mut self) -> Result<Statement, Diagnostic> {
        let keyword = self.advance();
        let body = self.parse_block("try body")?;
        let mut catches = Vec::new();
        let mut seen_codes: HashSet<String> = HashSet::new();
        let mut catch_all_seen = false;
        while self.check_keyword("catch") {
            let catch_token = self.advance();
            if catch_all_seen {
                return Err(self.fail_at(
                    "catch-all clause must be the final catch clause",
                    &catch_token,
                ));
            }
            let mut selector = CatchSelector::All;
            let mut line = catch_token.line;
            let mut column = catch_token.column;
            if self.match_symbol("(") {
                let selector_token =
                    self.expect_identifier("expected error code or 'str' in catch clause")?;
                if selector_token.text == "str" {
                    let name = self.expect_identifier("expected catch variable name")?;
                    selector = CatchSelector::Bind(name.text);
                    line = name.line;
                    column = name.column;
                    catch_all_seen = true;
                } else {
                    let code = named_code_for(&selector_token.text);
                    if !seen_codes.insert(code.clone()) {
                        return Err(
                            self.fail_at(format!("duplicate catch code '{code}'"), &selector_token)
                        );
                    }
                    selector = CatchSelector::Code(code);
                }
                self.expect_symbol(")", "expected ')' after catch selector")?;
            } else {
                catch_all_seen = true;
            }
            let body = self.parse_block("catch body")?;
            catches.push(CatchClause {
                selector,
                body,
                line,
                column,
            });
        }
        let finally = if self.match_keyword("finally") {
            Some(self.parse_block("finally body")?)
        } else {
            None
        };
        Ok(Statement {
            kind: StatementKind::Try {
                body,
                catches,
                finally,
            },
            line: keyword.line,
            column: keyword.column,
        })
    }

    fn parse_simple_statement(&mut self, require_semicolon: bool) -> Result<Statement, Diagnostic> {
        let start = self.current().clone();
        if self.match_keyword("const") {
            return self.parse_declaration(true);
        }
        if self.is_declaration_start() {
            return self.parse_declaration(false);
        }
        if self.looks_like_call() {
            let expression = self.parse_expression()?;
            if require_semicolon {
                self.expect_symbol(";", "expected ';' after call")?;
            }
            return Ok(Statement {
                kind: StatementKind::Expression(expression),
                line: start.line,
                column: start.column,
            });
        }
        let name = self.expect_identifier("expected a declaration, assignment, or print call")?;
        if self.check_symbol(".") {
            return Err(self.fail(
                "member assignment is not implemented in the Rust port yet; see rust-lynxer/TODO.md",
            ));
        }
        let assignment_operators = ["=", "+=", "-=", "*=", "/=", "%=", "**=", "/%="];
        if !assignment_operators.contains(&self.current().text.as_str()) {
            return Err(self.fail("expected assignment or call"));
        }
        let operation = self.advance().text;
        let value = self.parse_expression()?;
        if require_semicolon {
            self.expect_symbol(";", "expected ';' after assignment")?;
        }
        let value = if operation == "=" {
            value
        } else {
            let binary = compound_operator(&operation).ok_or_else(|| {
                self.fail(format!(
                    "unsupported compound assignment operator '{operation}'"
                ))
            })?;
            Expression::Binary {
                operation: binary.to_string(),
                left: Box::new(Expression::Variable {
                    name: name.text.clone(),
                    line: name.line,
                    column: name.column,
                }),
                right: Box::new(value),
                line: name.line,
                column: name.column,
            }
        };
        Ok(Statement {
            kind: StatementKind::Assign {
                name: name.text,
                value,
            },
            line: name.line,
            column: name.column,
        })
    }

    // --- expressions ----------------------------------------------------------

    fn parse_expression(&mut self) -> Result<Expression, Diagnostic> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Result<Expression, Diagnostic> {
        let mut expression = self.parse_xor()?;
        while self.match_keyword("or")
            || self.match_keyword("nor")
            || self.match_symbol("||")
            || self.match_symbol("!||")
        {
            let operation = self.previous().text.clone();
            let line = self.previous().line;
            let column = self.previous().column;
            let right = self.parse_xor()?;
            expression = Expression::Binary {
                operation,
                left: Box::new(expression),
                right: Box::new(right),
                line,
                column,
            };
        }
        Ok(expression)
    }

    fn parse_xor(&mut self) -> Result<Expression, Diagnostic> {
        let mut expression = self.parse_and()?;
        while self.match_keyword("xor") || self.match_keyword("xnor") {
            let operation = self.previous().text.clone();
            let line = self.previous().line;
            let column = self.previous().column;
            let right = self.parse_and()?;
            expression = Expression::Binary {
                operation,
                left: Box::new(expression),
                right: Box::new(right),
                line,
                column,
            };
        }
        Ok(expression)
    }

    fn parse_and(&mut self) -> Result<Expression, Diagnostic> {
        let mut expression = self.parse_not()?;
        while self.match_keyword("and")
            || self.match_keyword("nand")
            || self.match_symbol("&&")
            || self.match_symbol("!&&")
        {
            let operation = self.previous().text.clone();
            let line = self.previous().line;
            let column = self.previous().column;
            let right = self.parse_not()?;
            expression = Expression::Binary {
                operation,
                left: Box::new(expression),
                right: Box::new(right),
                line,
                column,
            };
        }
        Ok(expression)
    }

    fn parse_not(&mut self) -> Result<Expression, Diagnostic> {
        if self.match_keyword("not") || self.match_symbol("!!") {
            let token = self.previous().clone();
            let operand = self.parse_not()?;
            return Ok(Expression::Unary {
                operation: token.text,
                operand: Box::new(operand),
                line: token.line,
                column: token.column,
            });
        }
        self.parse_comparison()
    }

    fn parse_comparison(&mut self) -> Result<Expression, Diagnostic> {
        let mut expression = self.parse_bitwise_or()?;
        if self.check_keyword("not") && self.peek(1).text == "is" {
            let token = self.advance();
            self.advance();
            let right = self.parse_bitwise_or()?;
            return Ok(Expression::Binary {
                operation: "not is".to_string(),
                left: Box::new(expression),
                right: Box::new(right),
                line: token.line,
                column: token.column,
            });
        }
        if self.match_keyword("is") || self.match_keyword("isnt") {
            let token = self.previous().clone();
            let right = self.parse_bitwise_or()?;
            return Ok(Expression::Binary {
                operation: token.text,
                left: Box::new(expression),
                right: Box::new(right),
                line: token.line,
                column: token.column,
            });
        }
        while self.match_symbol("==")
            || self.match_symbol("!=")
            || self.match_symbol("<")
            || self.match_symbol("<=")
            || self.match_symbol(">")
            || self.match_symbol(">=")
        {
            let token = self.previous().clone();
            let right = self.parse_bitwise_or()?;
            expression = Expression::Binary {
                operation: token.text,
                left: Box::new(expression),
                right: Box::new(right),
                line: token.line,
                column: token.column,
            };
        }
        Ok(expression)
    }

    fn parse_bitwise_or(&mut self) -> Result<Expression, Diagnostic> {
        let mut expression = self.parse_bitwise_xor()?;
        while self.match_keyword("bitor")
            || self.match_keyword("bitnor")
            || self.match_symbol("|")
            || self.match_symbol("!|")
        {
            let token = self.previous().clone();
            let right = self.parse_bitwise_xor()?;
            expression = Expression::Binary {
                operation: token.text,
                left: Box::new(expression),
                right: Box::new(right),
                line: token.line,
                column: token.column,
            };
        }
        Ok(expression)
    }

    fn parse_bitwise_xor(&mut self) -> Result<Expression, Diagnostic> {
        let mut expression = self.parse_bitwise_and()?;
        while self.match_keyword("bitxor")
            || self.match_keyword("bitxnor")
            || self.match_symbol("^")
            || self.match_symbol("!^")
        {
            let token = self.previous().clone();
            let right = self.parse_bitwise_and()?;
            expression = Expression::Binary {
                operation: token.text,
                left: Box::new(expression),
                right: Box::new(right),
                line: token.line,
                column: token.column,
            };
        }
        Ok(expression)
    }

    fn parse_bitwise_and(&mut self) -> Result<Expression, Diagnostic> {
        let mut expression = self.parse_shift()?;
        while self.match_keyword("bitand")
            || self.match_keyword("bitnand")
            || self.match_symbol("&")
            || self.match_symbol("!&")
        {
            let token = self.previous().clone();
            let right = self.parse_shift()?;
            expression = Expression::Binary {
                operation: token.text,
                left: Box::new(expression),
                right: Box::new(right),
                line: token.line,
                column: token.column,
            };
        }
        Ok(expression)
    }

    fn parse_shift(&mut self) -> Result<Expression, Diagnostic> {
        let mut expression = self.parse_arithmetic()?;
        while self.match_keyword("bitleft")
            || self.match_keyword("bitright")
            || self.match_symbol("<<")
            || self.match_symbol(">>")
        {
            let token = self.previous().clone();
            let right = self.parse_arithmetic()?;
            expression = Expression::Binary {
                operation: token.text,
                left: Box::new(expression),
                right: Box::new(right),
                line: token.line,
                column: token.column,
            };
        }
        Ok(expression)
    }

    fn parse_arithmetic(&mut self) -> Result<Expression, Diagnostic> {
        let mut expression = self.parse_term()?;
        while self.match_symbol("+") || self.match_symbol("-") {
            let token = self.previous().clone();
            let right = self.parse_term()?;
            expression = Expression::Binary {
                operation: token.text,
                left: Box::new(expression),
                right: Box::new(right),
                line: token.line,
                column: token.column,
            };
        }
        Ok(expression)
    }

    fn parse_term(&mut self) -> Result<Expression, Diagnostic> {
        let mut expression = self.parse_power()?;
        while self.match_symbol("*")
            || self.match_symbol("/")
            || self.match_symbol("%")
            || self.match_symbol("/%")
        {
            let token = self.previous().clone();
            let right = self.parse_power()?;
            expression = Expression::Binary {
                operation: token.text,
                left: Box::new(expression),
                right: Box::new(right),
                line: token.line,
                column: token.column,
            };
        }
        Ok(expression)
    }

    fn parse_power(&mut self) -> Result<Expression, Diagnostic> {
        let expression = self.parse_factor()?;
        if self.match_symbol("**") {
            let token = self.previous().clone();
            let right = self.parse_power()?;
            return Ok(Expression::Binary {
                operation: "**".to_string(),
                left: Box::new(expression),
                right: Box::new(right),
                line: token.line,
                column: token.column,
            });
        }
        Ok(expression)
    }

    fn parse_factor(&mut self) -> Result<Expression, Diagnostic> {
        if self.match_symbol("+") {
            return self.parse_factor();
        }
        if self.check_symbol("-") || self.check_symbol("~") || self.check_keyword("bitnot") {
            let token = self.advance();
            if token.text == "-"
                && self.current().kind == TokenKind::Number
                && !self.current().text.contains('.')
            {
                let number = self.advance();
                let text = format!("-{}", number.text);
                return match text.parse::<i64>() {
                    Ok(value) => Ok(Expression::Int(value)),
                    Err(_) => Err(Diagnostic::new(
                        format!("integer literal '{text}' is out of range"),
                        number.line,
                        number.column,
                    )),
                };
            }
            let operand = self.parse_factor()?;
            return Ok(Expression::Unary {
                operation: token.text,
                operand: Box::new(operand),
                line: token.line,
                column: token.column,
            });
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<Expression, Diagnostic> {
        let token = self.advance();
        match token.kind {
            TokenKind::Number => {
                if token.text.contains('.') {
                    match token.text.parse::<f64>() {
                        Ok(value) => Ok(Expression::Float(value)),
                        Err(_) => Err(Diagnostic::new(
                            format!("invalid float literal '{}'", token.text),
                            token.line,
                            token.column,
                        )),
                    }
                } else {
                    match token.text.parse::<i64>() {
                        Ok(value) => Ok(Expression::Int(value)),
                        Err(_) => Err(Diagnostic::new(
                            format!("integer literal '{}' is out of range", token.text),
                            token.line,
                            token.column,
                        )),
                    }
                }
            }
            TokenKind::String => Ok(Expression::Str(token.text)),
            TokenKind::Char => Ok(Expression::Char(token.text)),
            TokenKind::InterpString => self.parse_interp(&token),
            TokenKind::Identifier => match token.text.as_str() {
                "true" => Ok(Expression::Bool(true)),
                "false" => Ok(Expression::Bool(false)),
                "none" => Ok(Expression::None),
                "new" => Err(Diagnostic::new(
                    "the Rust port does not implement 'new' yet; see rust-lynxer/TODO.md",
                    token.line,
                    token.column,
                )),
                "await" => Err(Diagnostic::new(
                    "the Rust port does not implement 'await' yet; see rust-lynxer/TODO.md",
                    token.line,
                    token.column,
                )),
                _ => {
                    let expression = Expression::Variable {
                        name: token.text.clone(),
                        line: token.line,
                        column: token.column,
                    };
                    self.parse_postfix(expression, &token)
                }
            },
            _ => {
                if token.text == "(" {
                    if self.check_symbol(")") {
                        self.advance();
                        return Ok(Expression::Tuple(Vec::new()));
                    }
                    if self.is_type_name(self.current()) && self.peek(1).kind != TokenKind::End {
                        let first = self.parse_typed_element()?;
                        if self.match_symbol(",") {
                            let mut elements = vec![first];
                            while !self.check_symbol(")") {
                                elements.push(self.parse_typed_element()?);
                                if !self.match_symbol(",") {
                                    break;
                                }
                            }
                            self.expect_symbol(")", "expected ')' after tuple")?;
                            return Ok(Expression::Tuple(elements));
                        }
                        self.expect_symbol(")", "expected ')' after expression")?;
                        return Ok(first);
                    }
                    let first = self.parse_expression()?;
                    if self.match_symbol(",") {
                        let mut elements = vec![first];
                        while !self.check_symbol(")") {
                            elements.push(self.parse_expression()?);
                            if !self.match_symbol(",") {
                                break;
                            }
                        }
                        self.expect_symbol(")", "expected ')' after tuple")?;
                        return Ok(Expression::Tuple(elements));
                    }
                    self.expect_symbol(")", "expected ')' after expression")?;
                    return Ok(first);
                }
                if token.text == "[" {
                    let mut elements = Vec::new();
                    if !self.check_symbol("]") {
                        loop {
                            if self.is_type_name(self.current()) {
                                elements.push(self.parse_typed_element()?);
                            } else {
                                elements.push(self.parse_expression()?);
                            }
                            if !self.match_symbol(",") {
                                break;
                            }
                        }
                    }
                    self.expect_symbol("]", "expected ']' after list literal")?;
                    return Ok(Expression::List(elements));
                }
                if token.text == "{" {
                    return Err(Diagnostic::new(
                        "the Rust port does not implement vargroup literals yet; see rust-lynxer/TODO.md",
                        token.line,
                        token.column,
                    ));
                }
                Err(Diagnostic::new(
                    "expected an expression",
                    token.line,
                    token.column,
                ))
            }
        }
    }

    fn parse_interp(&mut self, token: &Token) -> Result<Expression, Diagnostic> {
        let raw = token.text.as_bytes();
        let mut parts = Vec::new();
        let mut literal: Vec<u8> = Vec::new();
        let mut index = 0usize;
        while index < raw.len() {
            let current = raw[index];
            if current == b'\\' && index + 1 < raw.len() {
                let escaped = raw[index + 1];
                index += 2;
                match escaped {
                    b'n' => literal.push(b'\n'),
                    b'r' => literal.push(b'\r'),
                    b't' => literal.push(b'\t'),
                    b'\\' => literal.push(b'\\'),
                    b'"' => literal.push(b'"'),
                    b'e' => literal.push(0x1b),
                    b'{' => literal.push(b'{'),
                    b'}' => literal.push(b'}'),
                    other => {
                        return Err(Diagnostic::new(
                            format!("unknown string escape \\{}", other as char),
                            token.line,
                            token.column,
                        ));
                    }
                }
                continue;
            }
            if current == b'{' {
                let mut cursor = index + 1;
                let mut in_string = false;
                let mut end = None;
                while cursor < raw.len() {
                    let inner = raw[cursor];
                    if in_string {
                        if inner == b'\\' {
                            cursor += 2;
                            continue;
                        }
                        if inner == b'"' {
                            in_string = false;
                        }
                    } else if inner == b'"' {
                        in_string = true;
                    } else if inner == b'}' {
                        end = Some(cursor);
                        break;
                    }
                    cursor += 1;
                }
                let Some(end) = end else {
                    return Err(Diagnostic::new(
                        "missing '}' in interpolated string",
                        token.line,
                        token.column,
                    ));
                };
                let body = &raw[index + 1..end];
                if body.iter().all(|byte| *byte == b' ' || *byte == b'\t') {
                    return Err(Diagnostic::new(
                        "empty '{}' interpolation",
                        token.line,
                        token.column,
                    ));
                }
                let body = std::str::from_utf8(body).map_err(|_| {
                    Diagnostic::new(
                        "invalid expression in interpolated string",
                        token.line,
                        token.column,
                    )
                })?;
                parts.push(InterpPart::Literal(
                    String::from_utf8_lossy(&literal).into_owned(),
                ));
                literal.clear();
                let inner = parse_expression_text(body)
                    .map_err(|error| Diagnostic::new(error.message, token.line, token.column))?;
                parts.push(InterpPart::Expression(inner));
                index = end + 1;
                continue;
            }
            if current == b'}' {
                return Err(Diagnostic::new(
                    "stray '}' in interpolated string",
                    token.line,
                    token.column,
                ));
            }
            literal.push(current);
            index += 1;
        }
        parts.push(InterpPart::Literal(
            String::from_utf8_lossy(&literal).into_owned(),
        ));
        Ok(Expression::Interp {
            parts,
            line: token.line,
            column: token.column,
        })
    }

    fn parse_typed_element(&mut self) -> Result<Expression, Diagnostic> {
        let type_name = self.parse_type_name("expected element type")?;
        if self.check_symbol(",") || self.check_symbol("]") || self.check_symbol(")") {
            return Err(self.fail("expected value after element type"));
        }
        let expression = self.parse_factor()?;
        let (line, column) = expression_location(&expression);
        Ok(Expression::Coerce {
            expression: Box::new(expression),
            type_name,
            line,
            column,
        })
    }

    fn parse_postfix(
        &mut self,
        mut expression: Expression,
        start: &Token,
    ) -> Result<Expression, Diagnostic> {
        loop {
            if self.check_symbol("(") {
                self.advance();
                let arguments = self.parse_arguments()?;
                let name = qualified_name(&expression).ok_or_else(|| {
                    Diagnostic::new(
                        "only named functions can be called directly",
                        start.line,
                        start.column,
                    )
                })?;
                expression = Expression::Call {
                    name,
                    arguments,
                    line: start.line,
                    column: start.column,
                };
                continue;
            }
            if self.match_symbol(".") {
                let field = self.expect_identifier("expected name after '.'")?;
                if self.check_symbol("(") {
                    return Err(self.fail(
                        "method calls are not implemented in the Rust port yet; see rust-lynxer/TODO.md",
                    ));
                }
                expression = Expression::Dot {
                    object: Box::new(expression),
                    field: field.text,
                    line: start.line,
                    column: start.column,
                };
                continue;
            }
            break;
        }
        Ok(expression)
    }

    fn parse_arguments(&mut self) -> Result<Vec<Expression>, Diagnostic> {
        let mut arguments = Vec::new();
        if !self.check_symbol(")") {
            loop {
                arguments.push(self.parse_expression()?);
                if !self.match_symbol(",") {
                    break;
                }
            }
        }
        self.expect_symbol(")", "expected ')' after arguments")?;
        Ok(arguments)
    }
}

/// Parse a single expression from a string. Used by interpolation, which the
/// C++ parser feeds back through the lexer just like this.
pub fn parse_expression_text(source: &str) -> Result<Expression, Diagnostic> {
    let tokens = lynxer_lexer::Lexer::new(source)
        .scan()
        .map_err(|error| Diagnostic::new(error.message, error.line, error.column))?;
    let mut parser = Parser::new(tokens);
    let expression = parser.parse_expression()?;
    if parser.current().kind != TokenKind::End {
        return Err(parser.fail("invalid expression in interpolated string"));
    }
    Ok(expression)
}

fn compound_operator(assignment: &str) -> Option<&'static str> {
    match assignment {
        "+=" => Some("+"),
        "-=" => Some("-"),
        "*=" => Some("*"),
        "/=" => Some("/"),
        "%=" => Some("%"),
        "**=" => Some("**"),
        "/%=" => Some("/%"),
        _ => None,
    }
}

fn qualified_name(expression: &Expression) -> Option<String> {
    match expression {
        Expression::Variable { name, .. } => Some(name.clone()),
        Expression::Dot { object, field, .. } => {
            qualified_name(object).map(|base| format!("{base}.{field}"))
        }
        _ => None,
    }
}

fn expression_location(expression: &Expression) -> (i32, i32) {
    match expression {
        Expression::None
        | Expression::Bool(_)
        | Expression::Int(_)
        | Expression::Float(_)
        | Expression::Str(_)
        | Expression::Char(_)
        | Expression::List(_)
        | Expression::Tuple(_) => (0, 0),
        Expression::Interp { line, column, .. }
        | Expression::Coerce { line, column, .. }
        | Expression::Variable { line, column, .. }
        | Expression::Unary { line, column, .. }
        | Expression::Binary { line, column, .. }
        | Expression::Call { line, column, .. }
        | Expression::Dot { line, column, .. } => (*line, *column),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> ParseOutput {
        let tokens = lynxer_lexer::Lexer::new(source).scan().expect("lex");
        Parser::new(tokens).parse().expect("parse")
    }

    #[test]
    fn parses_entry_points_and_precedence() {
        let output = parse("fn setup(){}\nfn main(){ println(2 + 3 * 4); }");
        assert_eq!(output.program.functions.len(), 2);
        assert!(output.warnings.is_empty());
    }

    #[test]
    fn reports_missing_main() {
        let tokens = lynxer_lexer::Lexer::new("fn setup(){}")
            .scan()
            .expect("lex");
        let error = Parser::new(tokens).parse().expect_err("must reject");
        assert_eq!(error.message, "program must define fn main()");
    }

    #[test]
    fn deprecated_function_keyword_warns() {
        let output = parse("func setup(){}\nfn main(){}");
        assert_eq!(output.warnings.len(), 1);
        assert!(output.warnings[0].message.contains("deprecated"));
    }

    #[test]
    fn rejects_unsupported_syntax_explicitly() {
        let tokens = lynxer_lexer::Lexer::new("fn setup(){}\nfn main(){ import(\"x\"); }")
            .scan()
            .expect("lex");
        let error = Parser::new(tokens).parse().expect_err("must reject");
        assert!(error.message.contains("does not implement 'import'"));
    }
}
