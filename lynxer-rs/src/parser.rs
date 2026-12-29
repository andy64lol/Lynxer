//! Recursive-descent parser. The grammar and precedence chain follow
//! `lynxer/parser.cpp` exactly for the supported subset; unsupported syntax is
//! reported as an explicit "not implemented" error instead of being accepted
//! with different semantics.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use lynxer_lexer::{Token, TokenKind};

use crate::ast::{
    CatchClause, CatchSelector, ClassDefinition, ClassField, EnumDefinition, EnumField,
    EnumVariant, ExportSignature, ExportType, Expression, Function, InterpPart, Parameter, Program, ContractClause,
    Statement, StatementKind, StructDefinition, SwitchCase, TemplateDefinition, VargroupField,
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
    "dict",
    "vargroup",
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
    "vargroup",
    "dict",
    "int32x4",
    "int64x2",
    "float32x4",
    "float64x2",
    "uint32x4",
    "uint64x2",
    "bool32x4",
    "bool64x2",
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
    enums: HashMap<String, EnumDefinition>,
    structs: HashMap<String, StructDefinition>,
    templates: HashMap<String, TemplateDefinition>,
    classes: HashMap<String, ClassDefinition>,
    type_aliases: HashMap<String, String>,
    named_types: HashSet<String>,
    generic_type_names: HashSet<String>,
    current_constructor_parent: Option<String>,
    source_path: Option<PathBuf>,
}

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Self {
            tokens,
            index: 0,
            warnings: Vec::new(),
            loop_depth: 0,
            enums: HashMap::new(),
            structs: HashMap::new(),
            templates: HashMap::new(),
            classes: HashMap::new(),
            type_aliases: HashMap::new(),
            named_types: HashSet::new(),
            generic_type_names: HashSet::new(),
            current_constructor_parent: None,
            source_path: None,
        }
    }

    pub fn with_source_path(mut self, path: &Path) -> Self {
        self.source_path = Some(path.to_path_buf());
        self
    }

    /// Parse an entry-point program: `fn main()` is required.
    pub fn parse(mut self) -> Result<ParseOutput, Diagnostic> {
        self.parse_with(true)
    }

    /// Parse a source module. Modules have no entry point, so `fn main()` is
    /// optional (and ignored if present), matching `Parser::parseProgram(false, ...)`.
    pub fn parse_library(mut self) -> Result<ParseOutput, Diagnostic> {
        self.parse_with(false)
    }

    /// Parse and keep the warnings collected before a failure. The reference
    /// parser prints warnings as it goes, so a later error still shows the
    /// deprecation and missing-`setup` messages.
    pub fn parse_reporting(
        mut self,
        require_main: bool,
    ) -> (Result<ParseOutput, Diagnostic>, Vec<Warning>) {
        let result = self.parse_with(require_main);
        let warnings = std::mem::take(&mut self.warnings);
        (result, warnings)
    }

    fn parse_with(&mut self, require_main: bool) -> Result<ParseOutput, Diagnostic> {
        let source_path = self.source_path.clone();
        self.tokens = expand_macros(std::mem::take(&mut self.tokens), source_path.as_deref())?;
        let mut functions: HashMap<String, Function> = HashMap::new();
        let mut function_order: Vec<String> = Vec::new();
        while self.current().kind != TokenKind::End {
            let start = self.current().clone();
            let keyword = start.text.clone();
            if keyword == "enum" {
                let definition = self.parse_enum_definition()?;
                let name = definition.name.clone();
                if self.enums.insert(name.clone(), definition).is_some() {
                    return Err(self.fail_at(format!("duplicate enum '{name}'"), &start));
                }
                self.named_types.insert(name);
                continue;
            }
            if keyword == "struct" {
                let definition = self.parse_struct_definition()?;
                let name = definition.name.clone();
                if self.structs.insert(name.clone(), definition).is_some() {
                    return Err(self.fail_at(format!("duplicate named type '{name}'"), &start));
                }
                self.named_types.insert(name);
                continue;
            }
            if keyword == "template" {
                let definition = self.parse_template_definition()?;
                let name = definition.name.clone();
                if self.named_types.contains(&name) {
                    return Err(self.fail_at(format!("duplicate named type '{name}'"), &start));
                }
                self.named_types.insert(name.clone());
                self.templates.insert(name, definition);
                continue;
            }
            if keyword == "class" {
                let definition = self.parse_class_definition()?;
                let name = definition.name.clone();
                if self.named_types.contains(&name) {
                    return Err(self.fail_at(format!("duplicate named type '{name}'"), &start));
                }
                self.named_types.insert(name.clone());
                self.classes.insert(name, definition);
                continue;
            }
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
                let name = function.name.clone();
                collect_nested_functions(&function, &name, &mut functions);
                function_order.push(name.clone());
                functions.insert(name, function);
                continue;
            }
            if keyword == "export" {
                let function = self.parse_export()?;
                if functions.contains_key(&function.name) {
                    return Err(Diagnostic::new(
                        format!("duplicate function '{}'", function.name),
                        function.line,
                        function.column,
                    ));
                }
                function_order.push(function.name.clone());
                functions.insert(function.name.clone(), function);
                continue;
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
        if require_main && !functions.contains_key("main") {
            return Err(self.fail("program must define fn main()"));
        }
        let exports = {
            let mut exports = HashMap::new();
            for name in &function_order {
                if let Some(function) = functions.get(name) {
                    if let Some(signature) = &function.export_signature {
                        if let Ok(parsed) = parse_export_signature(signature) {
                            exports.insert(name.clone(), parsed);
                        }
                    }
                }
            }
            exports
        };
        Ok(ParseOutput {
            program: Program {
                functions,
                function_order,
                exports,
                enums: std::mem::take(&mut self.enums),
                structs: std::mem::take(&mut self.structs),
                templates: std::mem::take(&mut self.templates),
                classes: std::mem::take(&mut self.classes),
                type_aliases: std::mem::take(&mut self.type_aliases),
            },
            warnings: std::mem::take(&mut self.warnings),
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

    fn expect_string(&mut self, message: &str) -> Result<Token, Diagnostic> {
        if !matches!(
            self.current().kind,
            TokenKind::String | TokenKind::InterpString
        ) {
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

    fn warn(&mut self, message: impl Into<String>, token: &Token) {
        self.warnings
            .push(Warning::new(message, token.line, token.column));
    }

    fn is_type_name(&self, token: &Token) -> bool {
        token.kind == TokenKind::Identifier
            && (SCALAR_TYPES.contains(&token.text.as_str())
                || self.named_types.contains(&token.text)
                || self.generic_type_names.contains(&token.text))
    }

    fn parse_enum_definition(&mut self) -> Result<EnumDefinition, Diagnostic> {
        let keyword = self.advance();
        let name = self.expect_identifier("expected enum name")?;
        if self.named_types.contains(&name.text) {
            return Err(self.fail_at(format!("duplicate named type '{}'", name.text), &name));
        }

        let mut generic_params = Vec::new();
        let mut pushed_generics = Vec::new();
        if self.match_symbol("(") {
            while !self.check_symbol(")") {
                if !(self.current().kind == TokenKind::Identifier && self.current().text == "type") {
                    return Err(self.fail("expected 'type' in enum generic parameter"));
                }
                self.advance(); // type
                let generic_type = self.expect_identifier("expected generic type name")?;
                if !(self.current().kind == TokenKind::Identifier && self.current().text == "of") {
                    return Err(self.fail("expected 'of' after generic type name"));
                }
                self.advance(); // of
                let binds_field = self.expect_identifier("expected field name to bind generic type")?;
                if self.generic_type_names.insert(generic_type.text.clone()) {
                    pushed_generics.push(generic_type.text.clone());
                }
                generic_params.push(crate::ast::EnumGenericParam { type_name: generic_type.text, binds_field: binds_field.text });
                if !self.match_symbol(",") { break; }
            }
            self.expect_symbol(")", "expected ')' after enum generic parameters")?;
        }

        self.expect_symbol("=", "expected '=' after enum name")?;
        self.expect_symbol("[", "expected '[' before enum variants")?;
        let mut variants = Vec::new();
        let mut variant_names = HashSet::new();
        while !self.check_symbol("]") {
            let variant_name = self.expect_identifier("expected enum variant name")?;
            if !variant_names.insert(variant_name.text.clone()) {
                return Err(self.fail_at(
                    format!("duplicate enum variant '{}'", variant_name.text),
                    &variant_name,
                ));
            }
            let mut fields = Vec::new();
            let mut field_names = HashSet::new();
            if self.match_symbol("(") {
                if !self.check_symbol(")") {
                    loop {
                        let type_name = self.parse_type_name("expected enum payload type")?;
                        let field_name = self.expect_identifier("expected enum payload name")?;
                        if !field_names.insert(field_name.text.clone()) {
                            return Err(self.fail_at(
                                format!("duplicate enum field '{}'", field_name.text),
                                &field_name,
                            ));
                        }
                        fields.push(EnumField {
                            type_name,
                            name: field_name.text,
                        });
                        if !self.match_symbol(",") {
                            break;
                        }
                    }
                }
                self.expect_symbol(")", "expected ')' after enum payload")?;
            }
            variants.push(EnumVariant {
                name: variant_name.text,
                fields,
            });
            if !self.match_symbol(",") {
                break;
            }
        }
        self.expect_symbol("]", "expected ']' after enum variants")?;
        self.expect_symbol("{", "expected '{' after enum variants")?;
        let mut depth = 1usize;
        while depth > 0 {
            if self.current().kind == TokenKind::End {
                return Err(self.fail_at("unterminated enum body", &keyword));
            }
            if self.match_symbol("{") {
                depth += 1;
            } else if self.match_symbol("}") {
                depth -= 1;
            } else {
                self.advance();
            }
        }
        for g in pushed_generics { self.generic_type_names.remove(&g); }
        Ok(EnumDefinition {
            name: name.text,
            variants,
            generic_params,
        })
    }

    fn parse_struct_definition(&mut self) -> Result<StructDefinition, Diagnostic> {
        self.advance();
        let name = self.expect_identifier("expected struct name")?;
        if self.named_types.contains(&name.text) {
            return Err(self.fail_at(format!("duplicate named type '{}'", name.text), &name));
        }

        let mut generic_params = Vec::new();
        let mut pushed_generics = Vec::new();
        if self.match_symbol("(") {
            while !self.check_symbol(")") {
                if !(self.current().kind == TokenKind::Identifier && self.current().text == "type") {
                    return Err(self.fail("expected 'type' in struct generic parameter"));
                }
                self.advance(); // type
                let generic_type = self.expect_identifier("expected generic type name")?;
                if !(self.current().kind == TokenKind::Identifier && self.current().text == "of") {
                    return Err(self.fail("expected 'of' after generic type name"));
                }
                self.advance(); // of
                let binds_field = self.expect_identifier("expected field name to bind generic type")?;
                if self.generic_type_names.insert(generic_type.text.clone()) {
                    pushed_generics.push(generic_type.text.clone());
                }
                generic_params.push(crate::ast::StructGenericParam { type_name: generic_type.text, binds_field: binds_field.text });
                if !self.match_symbol(",") { break; }
            }
            self.expect_symbol(")", "expected ')' after struct generic parameters")?;
        }

        self.expect_symbol("{", "expected '{' before struct body")?;
        let mut fields = Vec::new();
        let mut field_names = HashSet::new();
        let mut methods = Vec::new();
        let mut method_names = HashSet::new();
        while !self.check_symbol("}") {
            if self.current().kind == TokenKind::End {
                return Err(self.fail_at("unterminated struct definition", &name));
            }
            if matches!(self.current().text.as_str(), "fn" | "local")
                && self.peek(1).kind == TokenKind::Identifier
                && self.peek(2).text == "("
            {
                let keyword = self.current().text.clone();
                let method = self.parse_function(&keyword)?;
                if !method_names.insert(method.name.clone()) {
                    return Err(self.fail_at(
                        format!("duplicate struct method '{}'", method.name),
                        &name,
                    ));
                }
                methods.push(method);
                continue;
            }
            let type_name = self.parse_type_name("expected struct field type")?;
            let field_name = self.expect_identifier("expected struct field name")?;
            if !field_names.insert(field_name.text.clone()) {
                return Err(self.fail_at(
                    format!("duplicate struct field '{}'", field_name.text),
                    &field_name,
                ));
            }
            self.expect_symbol(";", "expected ';' after struct field")?;
            fields.push(EnumField {
                type_name,
                name: field_name.text,
            });
        }
        self.expect_symbol("}", "expected '}' after struct definition")?;
        for g in pushed_generics { self.generic_type_names.remove(&g); }
        Ok(StructDefinition {
            name: name.text,
            fields,
            methods,
            generic_params,
        })
    }

    fn parse_template_definition(&mut self) -> Result<TemplateDefinition, Diagnostic> {
        self.advance();
        let name = self.expect_identifier("expected template name")?;
        if self.named_types.contains(&name.text) {
            return Err(self.fail_at(format!("duplicate named type '{}'", name.text), &name));
        }
        self.expect_symbol("(", "expected '(' after template name")?;
        let parameters = self.parse_parameters()?;
        if matches!(name.text.as_str(), "setup" | "main")
            && parameters
                .iter()
                .any(|parameter| parameter.infers_generic_type)
        {
            return Err(self.fail_at(
                "entry-point functions cannot use generic type parameters",
                &name,
            ));
        }
        let mut names = HashSet::new();
        let mut fields = Vec::with_capacity(parameters.len());
        for parameter in parameters {
            if !names.insert(parameter.name.clone()) {
                return Err(self.fail_at(
                    format!("duplicate template parameter '{}'", parameter.name),
                    &name,
                ));
            }
            if parameter.default.is_some() {
                return Err(self.fail_at("template parameters cannot have default values", &name));
            }
            fields.push(crate::ast::EnumField {
                type_name: parameter.type_name,
                name: parameter.name,
            });
        }
        let parent = if self.match_keyword("extending") {
            let parent =
                self.expect_identifier("expected parent template name after 'extending'")?;
            if !self.templates.contains_key(&parent.text) {
                return Err(self.fail_at(
                    format!(
                        "unknown parent template '{}' (declare it before '{}')",
                        parent.text, name.text
                    ),
                    &parent,
                ));
            }
            Some(parent.text)
        } else {
            None
        };
        self.expect_symbol("{", "expected '{' before template body")?;
        let mut field_names = names;
        let mut extra_fields = Vec::new();
        let mut methods = Vec::new();
        let mut method_names = HashSet::new();
        while !self.check_symbol("}") {
            if self.current().kind == TokenKind::End {
                return Err(self.fail_at("unterminated template definition", &name));
            }
            if matches!(self.current().text.as_str(), "fn" | "local")
                && self.peek(1).kind == TokenKind::Identifier
                && self.peek(2).text == "("
            {
                let keyword = self.current().text.clone();
                let method = self.parse_function(&keyword)?;
                if method.name == "init" {
                    return Err(self.fail_at(
                        "a template declares constructor parameters in its header; 'init' methods are not allowed",
                        &name,
                    ));
                }
                if !method_names.insert(method.name.clone()) {
                    return Err(self.fail_at(
                        format!("duplicate template method '{}'", method.name),
                        &name,
                    ));
                }
                methods.push(method);
                continue;
            }
            let constant = self.match_keyword("const");
            let type_name = self.parse_type_name("expected template field type")?;
            let field = self.expect_identifier("expected template field name")?;
            if !field_names.insert(field.text.clone()) {
                return Err(self.fail_at(
                    format!(
                        "template parameter or field '{}' is already declared",
                        field.text
                    ),
                    &field,
                ));
            }
            let initializer = if self.match_symbol("=") {
                Some(self.parse_expression()?)
            } else {
                None
            };
            self.expect_symbol(";", "expected ';' after template field")?;
            extra_fields.push(ClassField {
                type_name,
                name: field.text,
                constant,
                initializer,
            });
        }
        self.advance();
        Ok(TemplateDefinition {
            name: name.text,
            parent,
            parameters: fields,
            fields: extra_fields,
            methods,
        })
    }

    fn parse_class_definition(&mut self) -> Result<ClassDefinition, Diagnostic> {
        let keyword = self.advance();
        self.warn(
            "'class' declarations are deprecated; use 'template'",
            &keyword,
        );
        let name = self.expect_identifier("expected class name")?;
        if self.named_types.contains(&name.text) {
            return Err(self.fail_at(format!("duplicate named type '{}'", name.text), &name));
        }
        let parent = if self.match_keyword("extends") {
            let parent = self.expect_identifier("expected parent class name after 'extends'")?;
            if !self.classes.contains_key(&parent.text) {
                return Err(self.fail_at(
                    format!(
                        "unknown parent class '{}' (declare it before '{}')",
                        parent.text, name.text
                    ),
                    &parent,
                ));
            }
            Some(parent.text)
        } else {
            None
        };
        self.expect_symbol("{", "expected '{' before class body")?;
        let mut fields = Vec::new();
        let mut field_names = HashSet::new();
        let mut methods = Vec::new();
        let mut method_names = HashSet::new();
        while !self.check_symbol("}") {
            if self.current().kind == TokenKind::End {
                return Err(self.fail_at("unterminated class definition", &name));
            }
            if matches!(self.current().text.as_str(), "fn" | "local")
                && self.peek(1).kind == TokenKind::Identifier
                && self.peek(2).text == "("
            {
                let keyword = self.current().text.clone();
                let is_constructor = self.peek(1).text == "init";
                let previous_parent = std::mem::replace(
                    &mut self.current_constructor_parent,
                    is_constructor.then(|| parent.clone()).flatten(),
                );
                let parsed_method = self.parse_function(&keyword);
                self.current_constructor_parent = previous_parent;
                let method = parsed_method?;
                if !method_names.insert(method.name.clone()) {
                    return Err(
                        self.fail_at(format!("duplicate class method '{}'", method.name), &name)
                    );
                }
                methods.push(method);
                continue;
            }
            let constant = self.match_keyword("const");
            let type_name = self.parse_type_name("expected class field type")?;
            let field = self.expect_identifier("expected class field name")?;
            if !field_names.insert(field.text.clone()) {
                return Err(self.fail_at(format!("duplicate class field '{}'", field.text), &field));
            }
            let initializer = if self.match_symbol("=") {
                Some(self.parse_expression()?)
            } else {
                None
            };
            self.expect_symbol(";", "expected ';' after class field")?;
            fields.push(ClassField {
                type_name,
                name: field.text,
                constant,
                initializer,
            });
        }
        self.advance();
        Ok(ClassDefinition {
            name: name.text,
            parent,
            fields,
            methods,
        })
    }

    fn parse_export(&mut self) -> Result<Function, Diagnostic> {
        self.advance();
        let signature =
            self.expect_string("expected a quoted C signature string after 'export'")?;
        let name = self.expect_identifier("expected exported function name")?;
        if name.text == "setup" || name.text == "main" {
            return Err(self.fail_at(
                format!("cannot export entry-point function '{}'", name.text),
                &name,
            ));
        }
        self.expect_symbol("(", "expected '(' after exported function name")?;
        let parameters = self.parse_parameters()?;
        let return_type = if self.match_symbol("-") {
            self.expect_symbol(">", "expected '>' after '-' in return type")?;
            Some(self.parse_type_name("expected return type after '->'")?)
        } else if self.match_symbol(":") {
            Some(self.parse_type_name("expected return type after ':'")?)
        } else {
            None
        };
        if self.looks_like_codeblock_signature() {
            return Err(self.fail_at(
                "exported functions cannot declare codeblock parameters",
                &name,
            ));
        }
        let function = Function {
            name: name.text.clone(),
            parameters,
            codeblock_parameters: Vec::new(),
            return_type,
            export_signature: Some(signature.text.clone()),
            requires: Vec::new(),
            ensures: Vec::new(),
            generic_constraints: Vec::new(),
            statements: Vec::new(),
            line: name.line,
            column: name.column,
        };
        check_export_compatibility(&signature.text, &function)
            .map_err(|message| self.fail_at(message, &name))?;
        let statements = self.parse_block("function body")?;
        Ok(Function {
            statements,
            ..function
        })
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
        let outer_generic_types = self.generic_type_names.clone();
        let keyword_token = self.advance();
        if keyword != "fn" && keyword != "lambda" && keyword != "async" {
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
        let mut codeblock_parameters = Vec::new();
        let mut codeblock_names = HashSet::new();
        while self.looks_like_codeblock_signature() {
            let names = self.parse_codeblock_signature()?;
            for block_name in names {
                if !codeblock_names.insert(block_name.clone()) {
                    return Err(self.fail_at(
                        format!("duplicate codeblock parameter '{block_name}'"),
                        &name,
                    ));
                }
                if parameters
                    .iter()
                    .any(|parameter| parameter.name == block_name)
                {
                    return Err(self.fail_at(
                        format!("duplicate function parameter/codeblock name '{block_name}'"),
                        &name,
                    ));
                }
                codeblock_parameters.push(block_name);
            }
        }
        if matches!(name.text.as_str(), "setup" | "main") && !codeblock_parameters.is_empty() {
            return Err(self.fail_at(
                "entry-point functions cannot declare codeblock parameters",
                &name,
            ));
        }
        // Generic constraints: where T:number, U:integer
        let mut generic_constraints = Vec::new();
        if self.current().kind == TokenKind::Identifier && self.current().text == "where" {
            self.advance();
            loop {
                let type_name = self.expect_identifier("expected generic type name in where constraint")?;
                if self.match_symbol(":") {
                    // ok
                } else if self.current().kind == TokenKind::Identifier && self.current().text == "is" {
                    self.advance();
                } else {
                    return Err(self.fail("expected ':' or 'is' in generic constraint"));
                }
                let constraint = self.expect_identifier("expected generic constraint name")?;
                generic_constraints.push(crate::ast::GenericConstraint { type_name: type_name.text, constraint: constraint.text });
                if !self.match_symbol(",") { break; }
            }
        }
        // Function contracts: require(<expr>[, ...]) / ensure(<expr>[, ...])
        // Multiple conditions are allowed; all must be true.
        let mut requires = Vec::new();
        let mut ensures = Vec::new();
        while self.current().kind == TokenKind::Identifier
            && (self.current().text == "require" || self.current().text == "ensure")
        {
            let clause = self.advance();
            self.expect_symbol("(", &format!("expected '(' after '{}'", clause.text))?;
            loop {
                let expression = self.parse_expression()?;
                let cc = ContractClause { expression, line: clause.line, column: clause.column };
                if clause.text == "require" { requires.push(cc); } else { ensures.push(cc); }
                if !self.match_symbol(",") { break; }
            }
            self.expect_symbol(")", &format!("expected ')' after {} condition", clause.text))?;
        }
        let statements = self.parse_block("function body")?;
        self.generic_type_names = outer_generic_types;
        Ok(Function {
            name: name.text,
            parameters,
            codeblock_parameters,
            return_type,
            export_signature: None,
            requires,
            ensures,
            generic_constraints,
            statements,
            line: name.line,
            column: name.column,
        })
    }

    fn looks_like_codeblock_signature(&self) -> bool {
        if !self.check_symbol("{") {
            return false;
        }
        let mut depth = 0usize;
        for index in self.index..self.tokens.len() {
            if self.tokens[index].text == "{" {
                depth += 1;
            } else if self.tokens[index].text == "}" {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return self
                        .tokens
                        .get(index + 1)
                        .is_some_and(|token| token.text == "{");
                }
            }
        }
        false
    }

    fn parse_codeblock_signature(&mut self) -> Result<Vec<String>, Diagnostic> {
        self.expect_symbol("{", "expected '{' before codeblock parameters")?;
        let mut names = Vec::new();
        while !self.check_symbol("}") {
            names.push(
                self.expect_identifier("expected codeblock parameter name")?
                    .text,
            );
            if !self.match_symbol(",") {
                break;
            }
            if self.check_symbol("}") {
                return Err(self.fail("expected codeblock parameter after ','"));
            }
        }
        self.expect_symbol("}", "expected '}' after codeblock parameters")?;
        Ok(names)
    }

    fn parse_parameters(&mut self) -> Result<Vec<Parameter>, Diagnostic> {
        let mut parameters = Vec::new();
        let mut names: HashSet<String> = HashSet::new();
        let mut saw_default = false;
        if !self.check_symbol(")") {
            loop {
                let mut type_name = String::from("any");
                let mut infers_generic_type = false;
                if self.match_keyword("type") {
                    let generic_type = self.expect_identifier("expected generic type name")?;
                    if self.named_types.contains(&generic_type.text)
                        || SCALAR_TYPES.contains(&generic_type.text.as_str())
                    {
                        return Err(self.fail_at(
                            format!(
                                "generic type name '{}' conflicts with an existing type",
                                generic_type.text
                            ),
                            &generic_type,
                        ));
                    }
                    if !self.match_keyword("of") {
                        return Err(self.fail("expected 'of' after generic type name"));
                    }
                    type_name = generic_type.text.clone();
                    self.generic_type_names.insert(generic_type.text);
                    infers_generic_type = true;
                } else if self.is_type_name(self.current())
                    && self.peek(1).kind == TokenKind::Identifier
                {
                    type_name = self.advance().text;
                }
                let name = self.expect_identifier("expected parameter name")?;
                if !names.insert(name.text.clone()) {
                    return Err(
                        self.fail_at(format!("duplicate parameter name '{}'", name.text), &name)
                    );
                }
                let default = if self.match_symbol("=") {
                    if infers_generic_type {
                        return Err(self.fail_at(
                            "a generic type parameter cannot have a default value",
                            &name,
                        ));
                    }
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
                    infers_generic_type,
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
        if self.current().kind == TokenKind::Identifier
            && (self.current().text == "dict" || self.current().text == "vargroup")
        {
            return Ok(self.advance().text);
        }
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
        // Match `Parser::parseBlock`: every statement's reported location is
        // the first token of the statement, not the token that built its node.
        let start = self.current().clone();
        let mut statement = self.parse_statement_unlocated()?;
        statement.line = start.line;
        statement.column = start.column;
        Ok(statement)
    }

    fn parse_statement_unlocated(&mut self) -> Result<Statement, Diagnostic> {
        let start = self.current().clone();
        let text = start.text.clone();
        if text == "type" && self.peek(1).kind == TokenKind::Identifier && self.peek(2).text == "=" {
            let keyword = self.advance();
            let name = self.expect_identifier("expected type alias name")?;
            self.expect_symbol("=", "expected '=' in type alias")?;
            let target = self.parse_type_name("expected target type in type alias")?;
            self.expect_symbol(";", "expected ';' after type alias")?;
            if self.named_types.contains(&name.text) || SCALAR_TYPES.contains(&name.text.as_str()) {
                return Err(self.fail_at(format!("type alias '{}' conflicts with an existing type", name.text), &name));
            }
            self.named_types.insert(name.text.clone());
            self.type_aliases.insert(name.text, target);
            return Ok(Statement {
                kind: StatementKind::Expression(Expression::Int(0)),
                line: keyword.line,
                column: keyword.column,
            });
        }
        match text.as_str() {
            "build" => {
                self.advance();
                let template = self.expect_identifier("expected template name after 'build'")?;
                if !self.templates.contains_key(&template.text) {
                    return Err(self.fail_at(
                        format!("unknown or unsupported template '{}'", template.text),
                        &template,
                    ));
                }
                self.expect_symbol("(", "expected '(' after template name")?;
                let arguments = self.parse_arguments()?;
                if !self.match_keyword("named") {
                    return Err(self.fail("expected 'named' after build arguments"));
                }
                let variable = self.expect_identifier("expected variable name after 'named'")?;
                self.expect_symbol(";", "expected ';' after build statement")?;
                return Ok(Statement {
                    kind: StatementKind::Declare {
                        type_name: template.text.clone(),
                        name: variable.text,
                        value: Expression::New {
                            type_name: template.text,
                            arguments,
                            line: template.line,
                            column: template.column,
                        },
                        constant: false,
                    },
                    line: template.line,
                    column: template.column,
                });
            }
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
            "super" => {
                self.advance();
                let Some(parent) = self.current_constructor_parent.clone() else {
                    return Err(self.fail_at(
                        "super(...) is only valid inside an init() constructor of a class that extends another class",
                        &start,
                    ));
                };
                self.expect_symbol("(", "expected '(' after 'super'")?;
                let arguments = self.parse_arguments()?;
                self.expect_symbol(";", "expected ';' after super constructor call")?;
                return Ok(Statement {
                    kind: StatementKind::SuperConstructor { parent, arguments },
                    line: start.line,
                    column: start.column,
                });
            }
            "import" | "importAs" | "importAll" => return self.parse_import(&text, &start),
            "fn" | "func" | "lambda" | "local" | "async" => {
                if text == "async" && self.peek(1).text == "." {
                    let expression = self.parse_expression()?;
                    self.expect_symbol(";", "expected ';' after call")?;
                    return Ok(Statement {
                        kind: StatementKind::Expression(expression),
                        line: start.line,
                        column: start.column,
                    });
                }
                if self.peek(1).kind == TokenKind::Identifier && self.peek(2).text == "(" {
                    let function = self.parse_function(&text)?;
                    return Ok(Statement {
                        kind: StatementKind::NestedFunction(function),
                        line: start.line,
                        column: start.column,
                    });
                }
                return Err(self.fail_at(
                    format!("the Rust port does not implement '{text}' statements yet; see lynxer-rs/TODO.md"),
                    &start,
                ));
            }
            "exec" => return self.parse_exec(),
            "codeblock" => return self.parse_codeblock_declaration(),
            "shared" => return self.parse_shared_declaration(&start),
            "await" => {
                let expression = self.parse_expression()?;
                self.expect_symbol(";", "expected ';' after await statement")?;
                return Ok(Statement {
                    kind: StatementKind::Expression(expression),
                    line: start.line,
                    column: start.column,
                });
            }
            _ => {}
        }

        if self.is_declaration_start() {
            return self.parse_declaration(false);
        }
        if self.is_typed_field_assignment_start() {
            return self.parse_field_assignment(&start);
        }
        if self.looks_like_call() {
            let expression = self.parse_expression()?;
            if !matches!(expression, Expression::Call { .. }) {
                return Err(self.fail("expected assignment or call"));
            }
            let mut codeblocks = Vec::new();
            while self.check_symbol("{") {
                if self.peek(1).text == "{" {
                    self.advance();
                    self.advance();
                    let name = self
                        .expect_identifier("expected codeblock name inside '{{...}}")?
                        .text;
                    self.expect_symbol("}", "expected '}' after codeblock name")?;
                    self.expect_symbol("}", "expected '}' after codeblock reference")?;
                    codeblocks.push(crate::ast::CodeblockArgument {
                        name: Some(name),
                        body: Vec::new(),
                    });
                } else {
                    codeblocks.push(crate::ast::CodeblockArgument {
                        name: None,
                        body: self.parse_block("codeblock")?,
                    });
                }
            }
            if codeblocks.is_empty() {
                self.expect_symbol(";", "expected ';' after call")?;
            } else {
                self.match_symbol(";");
                return Ok(Statement {
                    kind: StatementKind::CallWithCodeblocks {
                        call: expression,
                        codeblocks,
                    },
                    line: start.line,
                    column: start.column,
                });
            }
            return Ok(Statement {
                kind: StatementKind::Expression(expression),
                line: start.line,
                column: start.column,
            });
        }
        self.parse_assignment(&start)
    }

    fn parse_exec(&mut self) -> Result<Statement, Diagnostic> {
        let start = self.advance();
        self.expect_symbol("(", "expected '(' after exec")?;
        let mut arguments = Vec::new();
        if !self.check_symbol(")") {
            loop {
                arguments.push(self.parse_expression()?);
                if !self.match_symbol(",") {
                    break;
                }
            }
        }
        self.expect_symbol(")", "expected ')' after exec arguments")?;
        let (block_name, body) = if self.check_symbol("{") && self.peek(1).text == "{" {
            self.advance();
            self.advance();
            let name = self
                .expect_identifier("expected codeblock name inside '{{...}}")?
                .text;
            self.expect_symbol("}", "expected '}' after codeblock name")?;
            self.expect_symbol("}", "expected '}' after codeblock reference")?;
            (Some(name), None)
        } else {
            (None, Some(self.parse_block("codeblock")?))
        };
        self.match_symbol(";");
        Ok(Statement {
            kind: StatementKind::Exec {
                arguments,
                block_name,
                body,
            },
            line: start.line,
            column: start.column,
        })
    }

    fn parse_codeblock_declaration(&mut self) -> Result<Statement, Diagnostic> {
        let start = self.advance();
        let name = self.expect_identifier("expected codeblock name")?;
        self.expect_symbol("=", "expected '=' in codeblock declaration")?;
        let body = self.parse_block("codeblock")?;
        self.match_symbol(";");
        Ok(Statement {
            kind: StatementKind::CodeblockDeclare {
                name: name.text,
                body,
            },
            line: start.line,
            column: start.column,
        })
    }

    fn parse_shared_declaration(&mut self, start: &Token) -> Result<Statement, Diagnostic> {
        self.advance();
        if !self.is_type_name(self.current()) || self.peek(1).kind != TokenKind::Identifier {
            return Err(self.fail_at(
                "shared declarations look like 'shared <type> <name> = <variable>;'",
                start,
            ));
        }
        let type_name = self.advance().text;
        let name = self.expect_identifier("expected shared variable name")?;
        self.expect_symbol("=", "expected '=' in shared declaration")?;
        let source =
            self.expect_identifier("shared declarations must alias an existing variable name")?;
        self.expect_symbol(";", "expected ';' after shared declaration")?;
        Ok(Statement {
            kind: StatementKind::SharedDeclare {
                type_name,
                name: name.text,
                source: source.text,
            },
            line: start.line,
            column: start.column,
        })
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
            let mut path = vec![name.text];
            while self.match_symbol(".") {
                path.push(
                    self.expect_identifier("expected field name after '.'")?
                        .text,
                );
            }
            let assignment_operators = ["=", "+=", "-=", "*=", "/=", "%=", "**=", "/%="];
            if !assignment_operators.contains(&self.current().text.as_str()) {
                return Err(self.fail("expected field assignment"));
            }
            let operation = self.advance().text;
            let value = self.parse_expression()?;
            self.expect_symbol(";", "expected ';' after field assignment")?;
            return Ok(Statement {
                kind: StatementKind::FieldAssign {
                    type_name: None,
                    path,
                    operation,
                    value,
                },
                line: start.line,
                column: start.column,
            });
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

    fn is_typed_field_assignment_start(&self) -> bool {
        self.is_type_name(self.current())
            && self.peek(1).kind == TokenKind::Identifier
            && self.peek(2).text == "."
    }

    fn parse_field_assignment(&mut self, start: &Token) -> Result<Statement, Diagnostic> {
        let type_name = self.advance().text;
        let root = self.expect_identifier("expected variable name before field path")?;
        let mut path = vec![root.text];
        while self.match_symbol(".") {
            path.push(
                self.expect_identifier("expected field name after '.'")?
                    .text,
            );
        }
        let assignment_operators = ["=", "+=", "-=", "*=", "/=", "%=", "**=", "/%="];
        if !assignment_operators.contains(&self.current().text.as_str()) {
            return Err(self.fail("expected field assignment"));
        }
        let operation = self.advance().text;
        let value = self.parse_expression()?;
        self.expect_symbol(";", "expected ';' after field assignment")?;
        Ok(Statement {
            kind: StatementKind::FieldAssign {
                type_name: Some(type_name),
                path,
                operation,
                value,
            },
            line: start.line,
            column: start.column,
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

    fn parse_import(&mut self, keyword: &str, start: &Token) -> Result<Statement, Diagnostic> {
        self.advance();
        self.expect_symbol("(", "expected '(' after import")?;
        let path_token = self.expect_string("expected module path string")?;
        let path = path_token.text.clone();
        let alias = if keyword == "importAs" {
            self.expect_symbol(",", "expected ',' after module path")?;
            let name = self.expect_string("expected module alias string")?;
            Some(name.text.clone())
        } else {
            None
        };
        self.expect_symbol(")", "expected ')' after import arguments")?;
        self.expect_symbol(";", "expected ';' after import")?;
        Ok(Statement {
            kind: StatementKind::Import {
                path,
                alias,
                all: keyword == "importAll",
            },
            line: start.line,
            column: start.column,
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
                "member assignment is not implemented in the Rust port yet; see lynxer-rs/TODO.md",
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
                        Err(_) => match token.text.parse::<u64>() {
                            Ok(value) => Ok(Expression::UInt64(value)),
                            Err(_) => Err(Diagnostic::new(
                                format!("integer literal '{}' is out of range", token.text),
                                token.line,
                                token.column,
                            )),
                        },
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
                "new" => {
                    let type_name = self.expect_identifier("expected type after 'new'")?;
                    self.expect_symbol("(", "expected '(' after type name")?;
                    let arguments = self.parse_arguments()?;
                    Ok(Expression::New {
                        type_name: type_name.text,
                        arguments,
                        line: token.line,
                        column: token.column,
                    })
                }
                "await" => Ok(Expression::Await {
                    expression: Box::new(self.parse_primary()?),
                    line: token.line,
                    column: token.column,
                }),
                _ => {
                    if token.text == "global"
                        && self.peek(0).text == "."
                        && self.peek(1).kind == TokenKind::Identifier
                    {
                        return Err(self.fail_at(
                            format!(
                                "the 'global.' prefix is no longer supported; use '{}' instead",
                                self.peek(1).text
                            ),
                            &token,
                        ));
                    }
                    // Typed exists: `int age exists`
                    if self.is_type_name(&token)
                        && self.current().kind == TokenKind::Identifier
                        && self.peek(1).kind == TokenKind::Identifier
                        && self.peek(1).text == "exists"
                    {
                        let name_tok = self.advance();
                        self.advance(); // exists
                        return Ok(Expression::Exists {
                            type_name: token.text.clone(),
                            name: name_tok.text.clone(),
                            line: token.line,
                            column: token.column,
                        });
                    }
                    // Untyped exists: `age exists`
                    if self.current().kind == TokenKind::Identifier && self.current().text == "exists" {
                        if self.is_type_name(&token) {
                            return Err(self.fail_at("expected variable name in typed exists check (use '<type> <name> exists')".to_string(), self.current()));
                        }
                        self.advance(); // exists
                        return Ok(Expression::Exists {
                            type_name: String::new(),
                            name: token.text.clone(),
                            line: token.line,
                            column: token.column,
                        });
                    }
                    let expression = Expression::Variable {
                        name: token.text.clone(),
                        line: token.line,
                        column: token.column,
                    };
                    let expr = self.parse_postfix(expression, &token)?;
                    if self.current().kind == TokenKind::Identifier && self.current().text == "exists" {
                        let exists_tok = self.advance();
                        return Ok(Expression::ExistsExpr {
                            target: Box::new(expr),
                            line: exists_tok.line,
                            column: exists_tok.column,
                        });
                    }
                    Ok(expr)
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
                    return self.parse_dict_literal(&token);
                }
                Err(Diagnostic::new(
                    "expected an expression",
                    token.line,
                    token.column,
                ))
            }
        }
    }

    fn parse_dict_literal(&mut self, token: &Token) -> Result<Expression, Diagnostic> {
        let mut fields = Vec::new();
        let mut names = HashSet::new();
        while !self.check_symbol("}") {
            if self.current().kind == TokenKind::End {
                return Err(self.fail_at("unterminated dict literal", token));
            }
            let constant = self.match_keyword("const");
            let type_token = self.expect_identifier("expected field type in dict")?;
            let name = self.expect_identifier("expected field name in dict")?;
            if !names.insert(name.text.clone()) {
                return Err(
                    self.fail_at(format!("duplicate dict field '{}'", name.text), &name)
                );
            }
            self.expect_symbol("=", "expected '=' after dict field name")?;
            let value = self.parse_expression()?;
            fields.push(VargroupField {
                type_name: type_token.text,
                name: name.text,
                value,
                constant,
                line: type_token.line,
                column: type_token.column,
            });
            if self.match_symbol(",") {
                continue;
            }
            if self.match_symbol(";") {
                if self.check_symbol("}") {
                    break;
                }
                continue;
            }
            if !self.check_symbol("}") {
                return Err(self.fail("expected ',' or ';' between dict fields"));
            }
        }
        self.expect_symbol("}", "expected '}' after dict literal")?;
        Ok(Expression::Vargroup(fields))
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
            // Exists checks (postfix safety net)
            if let Expression::Variable { name, .. } = &expression {
                // Untyped: age exists
                if self.current().kind == TokenKind::Identifier && self.current().text == "exists" {
                    let is_ty = matches!(name.as_str(), "int"|"float"|"str"|"bool"|"char"|"byte"|"bytes"|"any"|"num"|"list"|"tuple"|"function"|"codeblock"|"int8"|"int16"|"int32"|"int64"|"uint8"|"uint16"|"uint32"|"uint64"|"float32"|"float64"|"numBool"|"bit"|"sentinel"|"object"|"functionAddress");
                    if is_ty {
                        return Err(Diagnostic::new("expected variable name in typed exists check (use '<type> <name> exists')", self.current().line, self.current().column));
                    }
                    let exists_tok = self.advance();
                    expression = Expression::Exists { type_name: String::new(), name: name.clone(), line: exists_tok.line, column: exists_tok.column };
                    continue;
                }
                // Typed: int age exists (type parsed as variable)
                let is_ty = matches!(name.as_str(), "int"|"float"|"str"|"bool"|"char"|"byte"|"bytes"|"any"|"num"|"list"|"tuple"|"function"|"codeblock"|"int8"|"int16"|"int32"|"int64"|"uint8"|"uint16"|"uint32"|"uint64"|"float32"|"float64"|"numBool"|"bit"|"sentinel"|"object"|"functionAddress");
                if is_ty
                    && self.current().kind == TokenKind::Identifier
                    && self.peek(1).kind == TokenKind::Identifier
                    && self.peek(1).text == "exists"
                {
                    let name_tok = self.advance();
                    let exists_tok = self.advance();
                    expression = Expression::Exists { type_name: name.clone(), name: name_tok.text.clone(), line: exists_tok.line, column: exists_tok.column };
                    continue;
                }
            }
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
            if self.check_symbol(".")
                && self.peek(1).kind == TokenKind::Identifier
                && self.peek(2).text == "("
            {
                // A dotted call: build the qualified name first, then let the
                // `(` branch above turn it into a Call. Module namespaces use
                // this form (`text.reverse(...)`, `math.abs(...)`).
                self.advance();
                let field = self.advance();
                expression = Expression::Dot {
                    object: Box::new(expression),
                    field: field.text,
                    line: start.line,
                    column: start.column,
                };
                continue;
            }
            if self.match_symbol(".") {
                let field = self.expect_identifier("expected name after '.'")?;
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

#[derive(Clone)]
struct MacroDefinition {
    body: Vec<Token>,
    codeblock_parameters: Vec<String>,
}

fn macro_symbol(token: &Token, text: &str) -> bool {
    token.kind == TokenKind::Symbol && token.text == text
}

fn macro_identifier(token: &Token, text: &str) -> bool {
    token.kind == TokenKind::Identifier && token.text == text
}

fn matching_macro_delimiter(
    tokens: &[Token],
    open: usize,
    left: &str,
    right: &str,
) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        if macro_symbol(token, left) {
            depth += 1;
        } else if macro_symbol(token, right) {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

fn split_macro_arguments(tokens: &[Token], open: usize, close: usize) -> Vec<Vec<Token>> {
    if close == open + 1 {
        return Vec::new();
    }
    let mut arguments = Vec::new();
    let mut start = open + 1;
    let (mut parens, mut braces, mut brackets) = (0i32, 0i32, 0i32);
    for index in (open + 1)..close {
        match tokens[index].text.as_str() {
            "(" => parens += 1,
            ")" => parens -= 1,
            "{" => braces += 1,
            "}" => braces -= 1,
            "[" => brackets += 1,
            "]" => brackets -= 1,
            "," if parens == 0 && braces == 0 && brackets == 0 => {
                arguments.push(tokens[start..index].to_vec());
                start = index + 1;
            }
            _ => {}
        }
    }
    arguments.push(tokens[start..close].to_vec());
    arguments
}

fn parse_macro_block_names(tokens: &[Token], open: usize) -> Option<(Vec<String>, usize)> {
    let close = matching_macro_delimiter(tokens, open, "{", "}")?;
    if close + 1 >= tokens.len() || !macro_symbol(&tokens[close + 1], "{") {
        return None;
    }
    let mut names = Vec::new();
    let mut cursor = open + 1;
    while cursor < close {
        if tokens[cursor].kind != TokenKind::Identifier {
            return None;
        }
        names.push(tokens[cursor].text.clone());
        cursor += 1;
        if cursor == close {
            break;
        }
        if !macro_symbol(&tokens[cursor], ",") {
            return None;
        }
        cursor += 1;
    }
    Some((names, close))
}

fn public_macro_declarations(tokens: &[Token]) -> Result<Vec<Token>, Diagnostic> {
    let mut declarations = Vec::new();
    let mut brace_depth = 0i32;
    let mut index = 0usize;
    while index + 1 < tokens.len() && tokens[index].kind != TokenKind::End {
        if brace_depth == 0
            && macro_identifier(&tokens[index], "pub")
            && macro_identifier(&tokens[index + 1], "macro")
        {
            let mut cursor = index + 2;
            if cursor + 5 >= tokens.len()
                || tokens[cursor].kind != TokenKind::Identifier
                || !macro_symbol(&tokens[cursor + 1], "!")
                || !macro_symbol(&tokens[cursor + 2], "(")
                || !macro_symbol(&tokens[cursor + 3], "*")
                || !macro_identifier(&tokens[cursor + 4], "args")
            {
                return Err(Diagnostic::new(
                    "expected macro declaration 'macro name!(*args){...}'",
                    tokens[index].line,
                    tokens[index].column,
                ));
            }
            let parameter_close = matching_macro_delimiter(tokens, cursor + 2, "(", ")")
                .ok_or_else(|| {
                    Diagnostic::new(
                        "macro declarations must use the variadic parameter '*args'",
                        tokens[cursor].line,
                        tokens[cursor].column,
                    )
                })?;
            if parameter_close != cursor + 5 {
                return Err(Diagnostic::new(
                    "macro declarations must use the variadic parameter '*args'",
                    tokens[cursor].line,
                    tokens[cursor].column,
                ));
            }
            cursor = parameter_close + 1;
            while cursor < tokens.len() && macro_symbol(&tokens[cursor], "{") {
                let Some((_, close)) = parse_macro_block_names(tokens, cursor) else {
                    break;
                };
                cursor = close + 1;
            }
            if !macro_symbol(&tokens[cursor], "{") {
                return Err(Diagnostic::new(
                    "expected macro body",
                    tokens[index + 2].line,
                    tokens[index + 2].column,
                ));
            }
            let body_close =
                matching_macro_delimiter(tokens, cursor, "{", "}").ok_or_else(|| {
                    Diagnostic::new(
                        "unterminated macro body",
                        tokens[cursor].line,
                        tokens[cursor].column,
                    )
                })?;
            declarations.extend_from_slice(&tokens[index..=body_close]);
            index = body_close + 1;
            continue;
        }
        if macro_symbol(&tokens[index], "{") {
            brace_depth += 1;
        } else if macro_symbol(&tokens[index], "}") {
            brace_depth -= 1;
        }
        index += 1;
    }
    Ok(declarations)
}

fn imported_public_macros(
    tokens: &[Token],
    source_path: Option<&Path>,
) -> Result<Vec<Token>, Diagnostic> {
    let Some(source_path) = source_path else {
        return Ok(Vec::new());
    };
    let source_directory = source_path.parent().unwrap_or_else(|| Path::new("."));
    let mut imports = Vec::new();
    let mut seen = HashSet::new();
    for index in 0..tokens.len().saturating_sub(3) {
        if !matches!(tokens[index].text.as_str(), "import" | "importAs")
            || !macro_symbol(&tokens[index + 1], "(")
            || tokens[index + 2].kind != TokenKind::String
        {
            continue;
        }
        let requested = &tokens[index + 2].text;
        if crate::module::is_native_library(requested) {
            continue;
        }
        let Some(resolved) = crate::module::resolve_module_path(source_directory, requested) else {
            continue;
        };
        if !seen.insert(resolved.clone()) {
            continue;
        }
        let source = crate::module::read_source(&resolved).map_err(|error| {
            Diagnostic::new(
                format!("could not read module '{requested}': {error}"),
                tokens[index + 2].line,
                tokens[index + 2].column,
            )
        })?;
        let imported_tokens = lynxer_lexer::Lexer::new(&source).scan().map_err(|error| {
            Diagnostic::new(
                error.message,
                tokens[index + 2].line + error.line - 1,
                error.column,
            )
        })?;
        imports.extend(public_macro_declarations(&imported_tokens)?);
    }
    Ok(imports)
}

fn expand_macros(tokens: Vec<Token>, source_path: Option<&Path>) -> Result<Vec<Token>, Diagnostic> {
    let mut imported = imported_public_macros(&tokens, source_path)?;
    let mut original = tokens;
    if let Some(end) = original.pop() {
        imported.extend(original);
        imported.push(end);
    } else {
        imported.extend(original);
    }
    let tokens = imported;
    let mut removed = vec![false; tokens.len()];
    let mut macros: HashMap<String, MacroDefinition> = HashMap::new();
    let mut brace_depth = 0i32;
    let mut index = 0usize;
    while index + 1 < tokens.len() && tokens[index].kind != TokenKind::End {
        let is_public = macro_identifier(&tokens[index], "pub")
            && macro_identifier(&tokens[index + 1], "macro");
        let is_macro = macro_identifier(&tokens[index], "macro");
        if brace_depth == 0 && (is_public || is_macro) {
            let start = index;
            let mut cursor = index + usize::from(is_public) + 1;
            if cursor + 5 >= tokens.len()
                || tokens[cursor].kind != TokenKind::Identifier
                || !macro_symbol(&tokens[cursor + 1], "!")
                || !macro_symbol(&tokens[cursor + 2], "(")
                || !macro_symbol(&tokens[cursor + 3], "*")
                || !macro_identifier(&tokens[cursor + 4], "args")
            {
                return Err(Diagnostic::new(
                    "expected macro declaration 'macro name!(*args){...}'",
                    tokens[index].line,
                    tokens[index].column,
                ));
            }
            let parameter_close = matching_macro_delimiter(&tokens, cursor + 2, "(", ")")
                .ok_or_else(|| {
                    Diagnostic::new(
                        "macro declarations must use the variadic parameter '*args'",
                        tokens[cursor].line,
                        tokens[cursor].column,
                    )
                })?;
            if parameter_close != cursor + 5 {
                return Err(Diagnostic::new(
                    "macro declarations must use the variadic parameter '*args'",
                    tokens[cursor].line,
                    tokens[cursor].column,
                ));
            }
            let name = tokens[cursor].text.clone();
            let location = &tokens[cursor];
            cursor = parameter_close + 1;
            let mut codeblock_parameters = Vec::new();
            while cursor < tokens.len() && macro_symbol(&tokens[cursor], "{") {
                let Some((names, close)) = parse_macro_block_names(&tokens, cursor) else {
                    break;
                };
                for block_name in names {
                    if codeblock_parameters.contains(&block_name) {
                        return Err(Diagnostic::new(
                            format!("duplicate macro codeblock parameter '{block_name}'"),
                            tokens[cursor].line,
                            tokens[cursor].column,
                        ));
                    }
                    codeblock_parameters.push(block_name);
                }
                cursor = close + 1;
            }
            if !macro_symbol(&tokens[cursor], "{") {
                return Err(Diagnostic::new(
                    "expected macro body",
                    location.line,
                    location.column,
                ));
            }
            let body_open = cursor;
            let body_close =
                matching_macro_delimiter(&tokens, body_open, "{", "}").ok_or_else(|| {
                    Diagnostic::new(
                        "unterminated macro body",
                        tokens[body_open].line,
                        tokens[body_open].column,
                    )
                })?;
            if macros
                .insert(
                    name,
                    MacroDefinition {
                        body: tokens[body_open + 1..body_close].to_vec(),
                        codeblock_parameters,
                    },
                )
                .is_some()
            {
                return Err(Diagnostic::new(
                    format!(
                        "duplicate macro '{}'",
                        tokens[start + usize::from(is_public) + 1].text
                    ),
                    location.line,
                    location.column,
                ));
            }
            removed[start..=body_close].fill(true);
            index = body_close + 1;
            continue;
        }
        if macro_symbol(&tokens[index], "{") {
            brace_depth += 1;
        } else if macro_symbol(&tokens[index], "}") {
            brace_depth -= 1;
        }
        index += 1;
    }
    let remaining = tokens
        .into_iter()
        .zip(removed)
        .filter_map(|(token, remove)| (!remove).then_some(token))
        .collect::<Vec<_>>();
    expand_macro_invocations(&remaining, &macros, 0)
}

fn expand_macro_invocations(
    tokens: &[Token],
    macros: &HashMap<String, MacroDefinition>,
    depth: usize,
) -> Result<Vec<Token>, Diagnostic> {
    if depth > 64 {
        let token = tokens.first();
        return Err(Diagnostic::new(
            "macro expansion exceeded 64 nested expansions",
            token.map_or(1, |token| token.line),
            token.map_or(1, |token| token.column),
        ));
    }
    let mut output = Vec::new();
    let mut index = 0;
    while index < tokens.len() && tokens[index].kind != TokenKind::End {
        if tokens[index].kind != TokenKind::Identifier
            || index + 2 >= tokens.len()
            || !macro_symbol(&tokens[index + 1], "!")
            || !macro_symbol(&tokens[index + 2], "(")
        {
            output.push(tokens[index].clone());
            index += 1;
            continue;
        }
        let location = &tokens[index];
        let definition = macros.get(&location.text).ok_or_else(|| {
            Diagnostic::new(
                format!("unknown macro '{}'", location.text),
                location.line,
                location.column,
            )
        })?;
        let close = matching_macro_delimiter(tokens, index + 2, "(", ")").ok_or_else(|| {
            Diagnostic::new(
                "unterminated macro invocation",
                location.line,
                location.column,
            )
        })?;
        let arguments = split_macro_arguments(tokens, index + 2, close);
        let mut cursor = close + 1;
        let mut blocks = Vec::new();
        for _ in &definition.codeblock_parameters {
            if cursor >= tokens.len() || !macro_symbol(&tokens[cursor], "{") {
                return Err(Diagnostic::new(
                    format!(
                        "macro '{}' expects {} caller-supplied codeblock(s)",
                        location.text,
                        definition.codeblock_parameters.len()
                    ),
                    location.line,
                    location.column,
                ));
            }
            let block_close =
                matching_macro_delimiter(tokens, cursor, "{", "}").ok_or_else(|| {
                    Diagnostic::new(
                        "unterminated caller-supplied macro codeblock",
                        tokens[cursor].line,
                        tokens[cursor].column,
                    )
                })?;
            blocks.push(tokens[cursor..=block_close].to_vec());
            cursor = block_close + 1;
        }
        let mut substituted = Vec::new();
        let mut body_index = 0;
        while body_index < definition.body.len() {
            if macro_symbol(&definition.body[body_index], "*")
                && body_index + 1 < definition.body.len()
                && macro_identifier(&definition.body[body_index + 1], "args")
            {
                for (argument_index, argument) in arguments.iter().enumerate() {
                    if argument_index != 0 {
                        substituted.push(Token {
                            kind: TokenKind::Symbol,
                            text: ",".to_string(),
                            line: location.line,
                            column: location.column,
                            start: location.start,
                            end: location.end,
                        });
                    }
                    substituted.extend(argument.iter().cloned());
                }
                body_index += 2;
                continue;
            }
            if body_index + 4 < definition.body.len()
                && macro_symbol(&definition.body[body_index], "{")
                && macro_symbol(&definition.body[body_index + 1], "{")
                && definition.body[body_index + 2].kind == TokenKind::Identifier
                && macro_symbol(&definition.body[body_index + 3], "}")
                && macro_symbol(&definition.body[body_index + 4], "}")
            {
                if let Some(block_index) = definition
                    .codeblock_parameters
                    .iter()
                    .position(|parameter| parameter == &definition.body[body_index + 2].text)
                {
                    substituted.extend(blocks[block_index].iter().cloned());
                    body_index += 5;
                    continue;
                }
            }
            let mut token = definition.body[body_index].clone();
            token.line = location.line;
            token.column = location.column;
            substituted.push(token);
            body_index += 1;
        }
        output.extend(expand_macro_invocations(&substituted, macros, depth + 1)?);
        index = cursor;
    }
    if let Some(end) = tokens.iter().find(|token| token.kind == TokenKind::End) {
        output.push(end.clone());
    }
    Ok(output)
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

/// Register nested functions under dotted qualified names, recursively.
fn collect_nested_functions(
    function: &Function,
    prefix: &str,
    functions: &mut HashMap<String, Function>,
) {
    for statement in &function.statements {
        if let StatementKind::NestedFunction(nested) = &statement.kind {
            let qualified = format!("{prefix}.{}", nested.name);
            collect_nested_functions(nested, &qualified, functions);
            functions.insert(qualified, nested.clone());
        }
    }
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

fn check_export_compatibility(signature: &str, function: &Function) -> Result<(), String> {
    let (version, normalized) = if let Some(signature) = signature.strip_prefix("cdecl:v2:") {
        (true, signature)
    } else if let Some(signature) = signature.strip_prefix("v2:") {
        (true, signature)
    } else if let Some(signature) = signature.strip_prefix("cdecl:") {
        (false, signature)
    } else {
        (false, signature)
    };
    if version {
        return Err("exported functions do not support the v2 signature prefix".to_string());
    }
    let open = normalized.find('(');
    let close = normalized.rfind(')');
    let (Some(open), Some(close)) = (open, close) else {
        return Err(format!("invalid native function signature '{signature}'"));
    };
    if open >= close {
        return Err(format!("invalid native function signature '{signature}'"));
    }
    let result = &normalized[..open];
    let argument_text = &normalized[open + 1..close];
    let mut arguments = Vec::new();
    let mut start = 0;
    while start < argument_text.len() {
        if let Some(comma) = argument_text[start..].find(',') {
            arguments.push(argument_text[start..start + comma].trim());
            start += comma + 1;
        } else {
            arguments.push(argument_text[start..].trim());
            break;
        }
    }
    if arguments.len() != function.parameters.len() {
        return Err(format!(
            "exported function '{}' has {} parameter(s), but the C signature declares {}",
            function.name,
            function.parameters.len(),
            arguments.len()
        ));
    }
    for (parameter, c_type) in function.parameters.iter().zip(arguments) {
        if parameter.default.is_some() {
            return Err(format!(
                "exported function '{}' parameter '{}' cannot have a default value",
                function.name, parameter.name
            ));
        }
        if c_type == "void" {
            return Err(format!(
                "unsupported C type 'void' as an argument in '{signature}'"
            ));
        }
        let expected = export_type(c_type).ok_or_else(|| {
            let reason = match c_type {
                "value" => "exported functions do not support the 'value' type".to_string(),
                "..." => "exported functions do not support packed signatures".to_string(),
                _ => format!("unsupported C type '{c_type}'"),
            };
            format!("{reason} as an argument in '{signature}'")
        })?;
        if !export_type_matches(expected, &parameter.type_name) {
            return Err(format!(
                "exported function '{}' parameter '{}' has Lynxer type '{}', which does not match C type '{}'",
                function.name,
                parameter.name,
                parameter.type_name,
                export_c_type(expected)
            ));
        }
    }
    let return_type = export_type(result).ok_or_else(|| {
        let reason = match result {
            "value" => "exported functions do not support the 'value' type".to_string(),
            "..." => "exported functions do not support packed signatures".to_string(),
            _ => format!("unsupported C type '{result}'"),
        };
        format!("{reason} as a return type in '{signature}'")
    })?;
    let lynxer_return = function.return_type.as_deref().unwrap_or("any");
    if !export_type_matches(return_type, lynxer_return) {
        return Err(format!(
            "exported function '{}' returns Lynxer type '{}', which does not match C return type '{}'",
            function.name,
            lynxer_return,
            export_c_type(return_type)
        ));
    }
    Ok(())
}

pub fn parse_export_signature(signature: &str) -> Result<ExportSignature, String> {
    let normalized = if signature
        .strip_prefix("cdecl:v2:")
        .or_else(|| signature.strip_prefix("v2:"))
        .is_some()
    {
        return Err("exported functions do not support the v2 signature prefix".to_string());
    } else if let Some(value) = signature.strip_prefix("cdecl:") {
        value
    } else {
        signature
    };
    if normalized.starts_with("v2:") {
        return Err("exported functions do not support the v2 signature prefix".to_string());
    }
    let open = normalized.find('(');
    let close = normalized.rfind(')');
    let (Some(open), Some(close)) = (open, close) else {
        return Err(format!("invalid native function signature '{signature}'"));
    };
    let result = &normalized[..open];
    let argument_text = &normalized[open + 1..close];
    let return_type = export_type(result.trim())
        .ok_or_else(|| format!("unsupported C type '{}' as a return type", result.trim()))?;
    let mut parameters = Vec::new();
    if !argument_text.trim().is_empty() {
        for argument in argument_text.split(',') {
            parameters.push(export_type(argument.trim()).ok_or_else(|| {
                format!("unsupported C type '{}' as an argument", argument.trim())
            })?);
        }
    }
    Ok(ExportSignature {
        parameters,
        return_type,
    })
}

fn export_type(token: &str) -> Option<ExportType> {
    match token {
        "int64" | "uintptr" | "uint64" | "int32" | "uint32" | "int16" | "uint16" | "int8"
        | "uint8" => Some(ExportType::Int64),
        "float64" | "double" => Some(ExportType::Float64),
        "cstring" => Some(ExportType::CString),
        "bytes" => Some(ExportType::Bytes),
        "void" => Some(ExportType::Void),
        _ => None,
    }
}

fn export_type_matches(c_type: ExportType, lynxer_type: &str) -> bool {
    match c_type {
        ExportType::Int64 => matches!(
            lynxer_type,
            "int"
                | "int8"
                | "int16"
                | "int32"
                | "int64"
                | "uint8"
                | "uint16"
                | "uint32"
                | "uint64"
                | "byte"
                | "bit"
                | "bool"
                | "numBool"
        ),
        ExportType::Float64 => matches!(lynxer_type, "float" | "float32" | "float64" | "num"),
        ExportType::CString => lynxer_type == "str",
        ExportType::Bytes => lynxer_type == "bytes",
        ExportType::Void => matches!(lynxer_type, "any" | "none" | "void"),
    }
}

fn export_c_type(c_type: ExportType) -> &'static str {
    match c_type {
        ExportType::Int64 => "int64_t",
        ExportType::Float64 => "double",
        ExportType::CString => "const char*",
        ExportType::Bytes => "const uint8_t*",
        ExportType::Void => "void",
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
        | Expression::UInt64(_)
        | Expression::Float(_)
        | Expression::Str(_)
        | Expression::Char(_)
        | Expression::List(_)
        | Expression::Tuple(_)
        | Expression::Vargroup(_) => (0, 0),
        Expression::Await { line, column, .. }
        | Expression::EnumVariant { line, column, .. }
        | Expression::New { line, column, .. } => (*line, *column),
        Expression::Interp { line, column, .. }
        | Expression::Coerce { line, column, .. }
        | Expression::Variable { line, column, .. }
        | Expression::Exists { line, column, .. }
        | Expression::ExistsExpr { line, column, .. }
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
    fn expands_variadic_macro_tokens_before_parsing() {
        let tokens = lynxer_lexer::Lexer::new(
            "macro emit!(*args){ println(*args); }\nfn setup(){}\nfn main(){ emit!(\"expanded\", 42) }",
        )
        .scan()
        .expect("lex");
        let expanded = expand_macros(tokens, None).expect("expand");
        let texts = expanded
            .iter()
            .map(|token| token.text.as_str())
            .collect::<Vec<_>>();
        Parser::new(expanded.clone())
            .parse()
            .expect("parse expanded macro");
        assert!(!texts.contains(&"emit"));
        assert!(texts.contains(&"println"));
        assert_eq!(texts.iter().filter(|text| **text == "42").count(), 1);
        assert_eq!(texts.iter().filter(|text| **text == "expanded").count(), 1);
    }

    #[test]
    fn rejects_unsupported_syntax_explicitly() {
        let tokens = lynxer_lexer::Lexer::new("fn setup(){}\nfn main(){ lambda(); }")
            .scan()
            .expect("lex");
        let error = Parser::new(tokens).parse().expect_err("must reject");
        assert!(error.message.contains("does not implement 'lambda'"));
    }
}
