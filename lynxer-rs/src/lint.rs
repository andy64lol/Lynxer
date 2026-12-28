//! Port of `lynxer/lint.cpp`.
//!
//! Conservative whole-program checks over the parsed AST: unused variables and
//! parameters, unreachable statements and obvious type mismatches. Unknown
//! types and external functions are left to the runtime rather than guessed.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::ast::{ClassField, Expression, Function, InterpPart, Program, Statement, StatementKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Warning,
    Error,
}

impl Severity {
    pub fn name(self) -> &'static str {
        match self {
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

#[derive(Debug, Clone)]
pub struct LintDiagnostic {
    pub severity: Severity,
    pub line: i32,
    pub column: i32,
    pub message: String,
}

fn report(
    diagnostics: &mut Vec<LintDiagnostic>,
    severity: Severity,
    line: i32,
    column: i32,
    message: impl Into<String>,
) {
    diagnostics.push(LintDiagnostic {
        severity,
        line,
        column,
        message: message.into(),
    });
}

struct VariableInfo {
    type_name: String,
    name: String,
    line: i32,
    column: i32,
    reads: usize,
    parameter: bool,
}

type Scope = HashMap<String, Rc<RefCell<VariableInfo>>>;

struct Context<'a> {
    program: &'a Program,
    scopes: Vec<Scope>,
    generic_type_names: HashSet<String>,
    return_type: String,
    current_line: i32,
    current_column: i32,
}

impl<'a> Context<'a> {
    fn clone_for_function(&self) -> Self {
        Self {
            program: self.program,
            scopes: self.scopes.clone(),
            generic_type_names: self.generic_type_names.clone(),
            return_type: self.return_type.clone(),
            current_line: self.current_line,
            current_column: self.current_column,
        }
    }

    fn find_variable(&self, name: &str) -> Option<Rc<RefCell<VariableInfo>>> {
        for scope in self.scopes.iter().rev() {
            if let Some(found) = scope.get(name) {
                return Some(found.clone());
            }
        }
        None
    }

    fn declare(&mut self, info: VariableInfo) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(info.name.clone(), Rc::new(RefCell::new(info)));
        }
    }
}

fn strip_function_prefix(name: &str) -> &str {
    if let Some(rest) = name.strip_prefix("global.") {
        rest
    } else if let Some(rest) = name.strip_prefix("local.") {
        rest
    } else {
        name
    }
}

fn find_function<'a>(context: &'a Context, name: &str) -> Option<&'a Function> {
    context.program.functions.get(strip_function_prefix(name))
}

fn is_integer_type(type_name: &str) -> bool {
    matches!(
        type_name,
        "int"
            | "byte"
            | "numBool"
            | "bit"
            | "uint8"
            | "uint16"
            | "uint32"
            | "uint64"
            | "int8"
            | "int16"
            | "int32"
            | "int64"
    )
}

fn is_numeric_type(type_name: &str) -> bool {
    is_integer_type(type_name) || matches!(type_name, "num" | "float" | "float32" | "float64")
}

fn class_fields<'p>(program: &'p Program, name: &str) -> Option<&'p [ClassField]> {
    if let Some(definition) = program.classes.get(name) {
        return Some(&definition.fields);
    }
    program
        .templates
        .get(name)
        .map(|definition| &definition.fields[..])
}

fn class_parent<'p>(program: &'p Program, name: &str) -> Option<&'p str> {
    if let Some(definition) = program.classes.get(name) {
        return definition.parent.as_deref();
    }
    program
        .templates
        .get(name)
        .and_then(|definition| definition.parent.as_deref())
}

fn class_methods<'p>(program: &'p Program, name: &str) -> Option<&'p [Function]> {
    if let Some(definition) = program.classes.get(name) {
        return Some(&definition.methods);
    }
    program
        .templates
        .get(name)
        .map(|definition| &definition.methods[..])
}

fn class_is_a(program: &Program, actual: &str, expected: &str) -> bool {
    let mut current = Some(actual);
    while let Some(name) = current {
        if name == expected {
            return true;
        }
        current = class_parent(program, name);
    }
    false
}

fn class_lineage<'p>(program: &'p Program, name: &'p str) -> Vec<&'p str> {
    let mut lineage = Vec::new();
    let mut current = Some(name);
    while let Some(name) = current {
        lineage.push(name);
        current = class_parent(program, name);
    }
    lineage.reverse();
    lineage
}

fn find_class_method<'p>(program: &'p Program, class: &str, method: &str) -> Option<&'p Function> {
    for current in class_lineage(program, class).into_iter().rev() {
        if let Some(methods) = class_methods(program, current) {
            if let Some(found) = methods.iter().find(|item| item.name == method) {
                return Some(found);
            }
        }
    }
    None
}

fn find_field_type(program: &Program, receiver: &str, field: &str) -> Option<String> {
    if !receiver.is_empty() {
        for current in class_lineage(program, receiver) {
            if let Some(fields) = class_fields(program, current) {
                if let Some(found) = fields.iter().find(|item| item.name == field) {
                    return Some(found.type_name.clone());
                }
            }
        }
        if let Some(definition) = program.structs.get(receiver) {
            if let Some(found) = definition.fields.iter().find(|item| item.name == field) {
                return Some(found.type_name.clone());
            }
        }
    }
    None
}

fn can_assign(program: &Program, expected: &str, actual: &str) -> bool {
    if expected.is_empty()
        || expected == "any"
        || actual.is_empty()
        || actual == "any"
        || expected == actual
    {
        return true;
    }
    if expected == "num" || matches!(expected, "float" | "float32" | "float64") {
        return is_numeric_type(actual);
    }
    if expected == "int" {
        return is_integer_type(actual)
            || matches!(actual, "float" | "float32" | "float64" | "num");
    }
    if is_integer_type(expected) {
        return is_integer_type(actual);
    }
    if expected == "codeblock" && actual == "function" {
        return true;
    }
    if (class_fields(program, expected).is_some() || program.classes.contains_key(expected))
        && (class_fields(program, actual).is_some() || program.classes.contains_key(actual))
    {
        return class_is_a(program, actual, expected);
    }
    false
}

fn conversion_is_suspicious(expected: &str, actual: &str) -> bool {
    if expected == "int" && matches!(actual, "float" | "float32" | "float64" | "num") {
        return true;
    }
    is_integer_type(expected) && expected != "int" && actual == "int"
}

fn check_assignment(
    context: &Context,
    diagnostics: &mut Vec<LintDiagnostic>,
    expected: &str,
    actual: &str,
    line: i32,
    column: i32,
    subject: &str,
) {
    if actual.is_empty()
        || expected.is_empty()
        || expected == "any"
        || context.generic_type_names.contains(expected)
        || actual == "any"
    {
        return;
    }
    if !can_assign(context.program, expected, actual) {
        report(
            diagnostics,
            Severity::Error,
            line,
            column,
            format!("{subject} has type '{actual}', which cannot be assigned to '{expected}'"),
        );
    } else if conversion_is_suspicious(expected, actual) {
        report(
            diagnostics,
            Severity::Warning,
            line,
            column,
            format!(
                "{subject} converts '{actual}' to '{expected}'; the value may be rejected or lose information at runtime"
            ),
        );
    }
}

fn check_function_call(
    context: &Context,
    diagnostics: &mut Vec<LintDiagnostic>,
    function: &Function,
    argument_types: &[String],
) -> String {
    let required = function
        .parameters
        .iter()
        .filter(|parameter| parameter.default.is_none())
        .count();
    if argument_types.len() < required || argument_types.len() > function.parameters.len() {
        report(
            diagnostics,
            Severity::Error,
            context.current_line,
            context.current_column,
            format!(
                "function '{}' expects {} to {} arguments, received {}",
                function.name,
                required,
                function.parameters.len(),
                argument_types.len()
            ),
        );
    }
    let mut generic_types: HashMap<String, String> = HashMap::new();
    for (index, (parameter, actual)) in function.parameters.iter().zip(argument_types).enumerate() {
        let mut expected = parameter.type_name.clone();
        if parameter.infers_generic_type {
            if !actual.is_empty() {
                generic_types.insert(expected.clone(), actual.clone());
            }
            continue;
        }
        if let Some(generic) = generic_types.get(&expected) {
            expected = generic.clone();
        }
        check_assignment(
            context,
            diagnostics,
            &expected,
            actual,
            context.current_line,
            context.current_column,
            &format!("argument {} to '{}'", index + 1, function.name),
        );
    }
    generic_types
        .get(
            &function
                .return_type
                .clone()
                .unwrap_or_else(|| "any".to_string()),
        )
        .cloned()
        .unwrap_or_else(|| {
            function
                .return_type
                .clone()
                .unwrap_or_else(|| "any".to_string())
        })
}

fn infer(
    context: &mut Context,
    diagnostics: &mut Vec<LintDiagnostic>,
    expression: &Expression,
) -> String {
    match expression {
        Expression::None => "none".to_string(),
        Expression::Bool(_) => "bool".to_string(),
        Expression::Int(_) | Expression::UInt64(_) => "int".to_string(),
        Expression::Float(_) => "float".to_string(),
        Expression::Str(_) => "str".to_string(),
        Expression::Char(_) => "char".to_string(),
        Expression::List(elements) => {
            for element in elements {
                infer(context, diagnostics, element);
            }
            "list".to_string()
        }
        Expression::Tuple(elements) => {
            for element in elements {
                infer(context, diagnostics, element);
            }
            "tuple".to_string()
        }
        Expression::Vargroup(fields) => {
            for field in fields {
                infer(context, diagnostics, &field.value);
            }
            "dict".to_string()
        }
        Expression::EnumVariant { .. } => String::new(),
        Expression::New {
            type_name,
            arguments,
            ..
        } => {
            let argument_types: Vec<String> = arguments
                .iter()
                .map(|argument| infer(context, diagnostics, argument))
                .collect();
            if let Some(definition) = context.program.structs.get(type_name) {
                if argument_types.len() != definition.fields.len() {
                    report(
                        diagnostics,
                        Severity::Error,
                        context.current_line,
                        context.current_column,
                        format!(
                            "struct '{}' expects {} arguments, received {}",
                            type_name,
                            definition.fields.len(),
                            argument_types.len()
                        ),
                    );
                }
                for (field, actual) in definition.fields.iter().zip(&argument_types) {
                    check_assignment(
                        context,
                        diagnostics,
                        &field.type_name,
                        actual,
                        context.current_line,
                        context.current_column,
                        "struct field",
                    );
                }
                return type_name.clone();
            }
            if let Some(definition) = context.program.templates.get(type_name) {
                if argument_types.len() != definition.parameters.len() {
                    let expected = definition.parameters.len();
                    report(
                        diagnostics,
                        Severity::Error,
                        context.current_line,
                        context.current_column,
                        format!(
                            "template '{}' expects {} argument{}, received {}",
                            type_name,
                            expected,
                            if expected == 1 { "" } else { "s" },
                            argument_types.len()
                        ),
                    );
                }
                for (index, (parameter, actual)) in definition
                    .parameters
                    .iter()
                    .zip(&argument_types)
                    .enumerate()
                {
                    check_assignment(
                        context,
                        diagnostics,
                        &parameter.type_name,
                        actual,
                        context.current_line,
                        context.current_column,
                        &format!("argument {} to template '{}'", index + 1, type_name),
                    );
                }
                return type_name.clone();
            }
            if let Some(definition) = context.program.classes.get(type_name) {
                if let Some(constructor) =
                    find_class_method(context.program, &definition.name, "init")
                {
                    if argument_types.len() != constructor.parameters.len() {
                        report(
                            diagnostics,
                            Severity::Error,
                            context.current_line,
                            context.current_column,
                            format!(
                                "constructor for '{}' expects {} arguments, received {}",
                                type_name,
                                constructor.parameters.len(),
                                argument_types.len()
                            ),
                        );
                    }
                    for (parameter, actual) in constructor.parameters.iter().zip(&argument_types) {
                        check_assignment(
                            context,
                            diagnostics,
                            &parameter.type_name,
                            actual,
                            context.current_line,
                            context.current_column,
                            "constructor argument",
                        );
                    }
                } else if !argument_types.is_empty() {
                    report(
                        diagnostics,
                        Severity::Error,
                        context.current_line,
                        context.current_column,
                        format!(
                            "class '{}' has no init() constructor but arguments were given",
                            type_name
                        ),
                    );
                }
                return type_name.clone();
            }
            report(
                diagnostics,
                Severity::Error,
                context.current_line,
                context.current_column,
                format!("unknown type '{type_name}'"),
            );
            String::new()
        }
        Expression::Interp { parts, .. } => {
            for part in parts {
                if let InterpPart::Expression(part) = part {
                    infer(context, diagnostics, part);
                }
            }
            "str".to_string()
        }
        Expression::Coerce {
            expression,
            type_name,
            ..
        } => {
            let actual = infer(context, diagnostics, expression);
            check_assignment(
                context,
                diagnostics,
                type_name,
                &actual,
                context.current_line,
                context.current_column,
                "explicit conversion",
            );
            type_name.clone()
        }
        Expression::Variable { name, .. } => {
            if let Some(info) = context.find_variable(name) {
                info.borrow_mut().reads += 1;
                return info.borrow().type_name.clone();
            }
            if find_function(context, name).is_some() {
                return "function".to_string();
            }
            String::new()
        }
        Expression::Exists { name, .. } => {
            if let Some(info) = context.find_variable(name) {
                info.borrow_mut().reads += 1;
            }
            "bool".to_string()
        }
        Expression::ExistsExpr { target, .. } => {
            infer(context, diagnostics, target);
            "bool".to_string()
        }
        Expression::Unary {
            operation, operand, ..
        } => {
            let operand = infer(context, diagnostics, operand);
            if operation == "not" || operation == "!!" {
                "bool".to_string()
            } else {
                operand
            }
        }
        Expression::Await { expression, .. } => {
            infer(context, diagnostics, expression);
            String::new()
        }
        Expression::Binary {
            operation,
            left,
            right,
            ..
        } => {
            let left = infer(context, diagnostics, left);
            let right = infer(context, diagnostics, right);
            if matches!(
                operation.as_str(),
                "is" | "isnt"
                    | "=="
                    | "!="
                    | "<"
                    | ">"
                    | "<="
                    | ">="
                    | "and"
                    | "or"
                    | "xor"
                    | "&&"
                    | "||"
            ) {
                return "bool".to_string();
            }
            if operation == "+" && left == "str" && right == "str" {
                return "str".to_string();
            }
            if is_numeric_type(&left) && is_numeric_type(&right) {
                return if matches!(left.as_str(), "float" | "float32" | "float64")
                    || matches!(right.as_str(), "float" | "float32" | "float64")
                {
                    "float".to_string()
                } else {
                    "int".to_string()
                };
            }
            String::new()
        }
        Expression::Call {
            name, arguments, ..
        } => {
            let argument_types: Vec<String> = arguments
                .iter()
                .map(|argument| infer(context, diagnostics, argument))
                .collect();
            if let Some(callee) = context.find_variable(name) {
                callee.borrow_mut().reads += 1;
                let type_name = callee.borrow().type_name.clone();
                if type_name != "any" && type_name != "function" && type_name != "codeblock" {
                    report(
                        diagnostics,
                        Severity::Error,
                        context.current_line,
                        context.current_column,
                        format!("value '{name}' of type '{type_name}' is not callable"),
                    );
                }
                return String::new();
            }
            if name.contains('.') {
                let mut segments = name.split('.');
                let root = segments.next().unwrap_or("");
                let method = name.rsplit('.').next().unwrap_or("");
                if context.find_variable(root).is_none() {
                    if let Some(function) = find_function(context, name) {
                        return check_function_call(
                            context,
                            diagnostics,
                            function,
                            &argument_types,
                        );
                    }
                } else {
                    let root_variable = context.find_variable(root);
                    if let Some(root_variable) = &root_variable {
                        root_variable.borrow_mut().reads += 1;
                    }
                    let mut receiver = root_variable
                        .map(|info| info.borrow().type_name.clone())
                        .unwrap_or_default();
                    let parts: Vec<&str> = name.split('.').collect();
                    for field in &parts[1..parts.len().saturating_sub(1)] {
                        receiver =
                            find_field_type(context.program, &receiver, field).unwrap_or_default();
                    }
                    if let Some(method_function) =
                        find_class_method(context.program, &receiver, method)
                    {
                        if argument_types.len() != method_function.parameters.len() {
                            report(
                                diagnostics,
                                Severity::Error,
                                context.current_line,
                                context.current_column,
                                format!(
                                    "method '{}' expects {} arguments, received {}",
                                    method,
                                    method_function.parameters.len(),
                                    argument_types.len()
                                ),
                            );
                        }
                        for (index, (parameter, actual)) in method_function
                            .parameters
                            .iter()
                            .zip(&argument_types)
                            .enumerate()
                        {
                            check_assignment(
                                context,
                                diagnostics,
                                &parameter.type_name,
                                actual,
                                context.current_line,
                                context.current_column,
                                &format!("argument {} to method '{}'", index + 1, method),
                            );
                        }
                    }
                    return String::new();
                }
            }
            if let Some(function) = find_function(context, name) {
                return check_function_call(context, diagnostics, function, &argument_types);
            }
            let bare = strip_function_prefix(name);
            if matches!(bare, "toString" | "str") {
                return "str".to_string();
            }
            if matches!(bare, "len" | "count" | "size") {
                return "int".to_string();
            }
            if matches!(bare, "println" | "printlnf" | "print" | "printf" | "write") {
                return "none".to_string();
            }
            String::new()
        }
        Expression::Dot { object, field, .. } => {
            let receiver = infer(context, diagnostics, object);
            find_field_type(context.program, &receiver, field).unwrap_or_default()
        }
    }
}

fn terminates(statement: &Statement) -> bool {
    match &statement.kind {
        StatementKind::Return(_) | StatementKind::Break | StatementKind::Continue => true,
        StatementKind::If {
            branches,
            else_body,
        } => {
            else_body.is_some()
                && branches.iter().all(|(_, body)| statements_terminate(body))
                && else_body
                    .as_ref()
                    .is_some_and(|body| statements_terminate(body))
        }
        StatementKind::Try {
            body,
            catches,
            finally,
        } => {
            if finally
                .as_ref()
                .is_some_and(|body| statements_terminate(body))
            {
                return true;
            }
            statements_terminate(body)
                && catches
                    .iter()
                    .all(|clause| statements_terminate(&clause.body))
        }
        StatementKind::Switch { cases, .. } => {
            let has_default = cases.iter().any(|case| case.pattern.is_none());
            has_default && cases.iter().all(|case| statements_terminate(&case.body))
        }
        _ => false,
    }
}

fn statements_terminate(statements: &[Statement]) -> bool {
    statements.iter().any(terminates)
}

fn analyze_function(
    parent: &Context,
    function: &Function,
    receiver_type: Option<&str>,
    diagnostics: &mut Vec<LintDiagnostic>,
) {
    let mut context = parent.clone_for_function();
    context.return_type = function
        .return_type
        .clone()
        .unwrap_or_else(|| "any".to_string());
    context.scopes.push(HashMap::new());
    for parameter in &function.parameters {
        let type_name = if parameter.infers_generic_type {
            context
                .generic_type_names
                .insert(parameter.type_name.clone());
            "any".to_string()
        } else {
            parameter.type_name.clone()
        };
        context.declare(VariableInfo {
            type_name,
            name: parameter.name.clone(),
            line: function.line,
            // Match `lint.cpp`: function parameters report a line but no
            // column, while method parameters carry both.
            column: 0,
            reads: 0,
            parameter: true,
        });
    }
    if let Some(receiver_type) = receiver_type {
        context.declare(VariableInfo {
            type_name: receiver_type.to_string(),
            name: "this".to_string(),
            line: 0,
            column: 0,
            reads: 0,
            parameter: false,
        });
    }
    analyze_statements(&mut context, &function.statements, diagnostics);
    if let Some(scope) = context.scopes.last() {
        for info in scope.values() {
            let info = info.borrow();
            if info.name == "this" || info.reads != 0 {
                continue;
            }
            let kind = if info.parameter {
                "unused parameter '"
            } else {
                "unused variable '"
            };
            report(
                diagnostics,
                Severity::Warning,
                info.line,
                info.column,
                format!("{kind}{}'", info.name),
            );
        }
    }
}

fn analyze_statements(
    context: &mut Context,
    statements: &[Statement],
    diagnostics: &mut Vec<LintDiagnostic>,
) {
    let mut unreachable = false;
    for statement in statements {
        let line = statement.line;
        let column = statement.column;
        context.current_line = line;
        context.current_column = column;
        if unreachable {
            report(
                diagnostics,
                Severity::Warning,
                line,
                column,
                "unreachable statement",
            );
        }

        match &statement.kind {
            StatementKind::Declare {
                type_name,
                name,
                value,
                ..
            } => {
                let actual = infer(context, diagnostics, value);
                check_assignment(
                    context,
                    diagnostics,
                    type_name,
                    &actual,
                    line,
                    column,
                    &format!("initializer for '{name}'"),
                );
                context.declare(VariableInfo {
                    type_name: type_name.clone(),
                    name: name.clone(),
                    line,
                    column,
                    reads: 0,
                    parameter: false,
                });
            }
            StatementKind::SharedDeclare {
                type_name,
                name,
                source,
            } => {
                let source_info = context.find_variable(source);
                if let Some(source_info) = source_info {
                    source_info.borrow_mut().reads += 1;
                    let source_type = source_info.borrow().type_name.clone();
                    check_assignment(
                        context,
                        diagnostics,
                        type_name,
                        &source_type,
                        line,
                        column,
                        &format!("shared initializer for '{name}'"),
                    );
                }
                context.declare(VariableInfo {
                    type_name: type_name.clone(),
                    name: name.clone(),
                    line,
                    column,
                    reads: 0,
                    parameter: false,
                });
            }
            StatementKind::Assign { name, value } => {
                let actual = infer(context, diagnostics, value);
                if let Some(target) = context.find_variable(name) {
                    target.borrow_mut().reads += 1;
                    let target_type = target.borrow().type_name.clone();
                    check_assignment(
                        context,
                        diagnostics,
                        &target_type,
                        &actual,
                        line,
                        column,
                        &format!("assignment to '{name}'"),
                    );
                }
            }
            StatementKind::FieldAssign {
                type_name,
                path,
                value,
                ..
            } => {
                if let Some(field) = path.first() {
                    let target = context.find_variable(field);
                    if let Some(target) = target {
                        target.borrow_mut().reads += 1;
                        let target_type = target.borrow().type_name.clone();
                        let mut field_type = type_name.clone().unwrap_or_default();
                        if field_type.is_empty() && path.len() > 1 {
                            field_type = find_field_type(context.program, &target_type, &path[1])
                                .unwrap_or_default();
                        }
                        let actual = infer(context, diagnostics, value);
                        check_assignment(
                            context,
                            diagnostics,
                            &field_type,
                            &actual,
                            line,
                            column,
                            "field assignment",
                        );
                    } else {
                        infer(context, diagnostics, value);
                    }
                } else {
                    infer(context, diagnostics, value);
                }
            }
            StatementKind::Expression(expression) => {
                infer(context, diagnostics, expression);
            }
            // `lint.cpp` has no case for `exec` blocks or codeblock
            // declarations, so their bodies are intentionally skipped.
            StatementKind::CallWithCodeblocks { .. } | StatementKind::CodeblockDeclare { .. } => {}
            StatementKind::Exec { .. } => {}
            StatementKind::If {
                branches,
                else_body,
            } => {
                for (condition, body) in branches {
                    infer(context, diagnostics, condition);
                    analyze_statements(context, body, diagnostics);
                }
                if let Some(body) = else_body {
                    analyze_statements(context, body, diagnostics);
                }
            }
            StatementKind::While { condition, body } => {
                infer(context, diagnostics, condition);
                analyze_statements(context, body, diagnostics);
            }
            StatementKind::DoWhile { condition, body } => {
                analyze_statements(context, body, diagnostics);
                if let Some(condition) = condition {
                    infer(context, diagnostics, condition);
                }
            }
            StatementKind::For {
                initializer,
                condition,
                update,
                body,
            } => {
                match &initializer.kind {
                    StatementKind::Declare {
                        type_name,
                        name,
                        value,
                        ..
                    } => {
                        let actual = infer(context, diagnostics, value);
                        check_assignment(
                            context,
                            diagnostics,
                            type_name,
                            &actual,
                            line,
                            column,
                            "for initializer",
                        );
                        context.declare(VariableInfo {
                            type_name: type_name.clone(),
                            name: name.clone(),
                            line,
                            column,
                            reads: 0,
                            parameter: false,
                        });
                    }
                    StatementKind::Assign { value, .. } => {
                        infer(context, diagnostics, value);
                    }
                    StatementKind::Expression(expression) => {
                        infer(context, diagnostics, expression);
                    }
                    _ => {}
                }
                infer(context, diagnostics, condition);
                analyze_statements(context, body, diagnostics);
                match &update.kind {
                    StatementKind::Assign { value, .. } => {
                        infer(context, diagnostics, value);
                    }
                    StatementKind::Expression(expression) => {
                        infer(context, diagnostics, expression);
                    }
                    _ => {}
                }
            }
            StatementKind::RangeFor {
                type_name,
                name,
                start,
                end,
                step,
                body,
                ..
            } => {
                infer(context, diagnostics, start);
                infer(context, diagnostics, end);
                if let Some(step) = step {
                    infer(context, diagnostics, step);
                }
                context.declare(VariableInfo {
                    type_name: type_name.clone(),
                    name: name.clone(),
                    line,
                    column,
                    reads: 0,
                    parameter: false,
                });
                analyze_statements(context, body, diagnostics);
            }
            StatementKind::Iterate { count, body } => {
                infer(context, diagnostics, count);
                analyze_statements(context, body, diagnostics);
            }
            StatementKind::Forever { body } => {
                analyze_statements(context, body, diagnostics);
            }
            StatementKind::Switch { value, cases } => {
                infer(context, diagnostics, value);
                for case in cases {
                    if let Some(pattern) = &case.pattern {
                        infer(context, diagnostics, pattern);
                    }
                    analyze_statements(context, &case.body, diagnostics);
                }
            }
            StatementKind::Try {
                body,
                catches,
                finally,
            } => {
                analyze_statements(context, body, diagnostics);
                for clause in catches {
                    if let crate::ast::CatchSelector::Bind(name) = &clause.selector {
                        context.declare(VariableInfo {
                            type_name: "str".to_string(),
                            name: name.clone(),
                            line: clause.line,
                            column: clause.column,
                            reads: 0,
                            parameter: false,
                        });
                    }
                    analyze_statements(context, &clause.body, diagnostics);
                }
                if let Some(finally) = finally {
                    analyze_statements(context, finally, diagnostics);
                }
            }
            StatementKind::NestedFunction(function) => {
                analyze_function(context, function, None, diagnostics);
            }
            StatementKind::SuperConstructor { parent, arguments } => {
                let mut argument_types = Vec::new();
                for argument in arguments {
                    argument_types.push(infer(context, diagnostics, argument));
                }
                let constructor = find_class_method(context.program, parent, "init");
                if let Some(constructor) = constructor {
                    if argument_types.len() != constructor.parameters.len() {
                        report(
                            diagnostics,
                            Severity::Error,
                            line,
                            column,
                            format!(
                                "parent constructor expects {} arguments, received {}",
                                constructor.parameters.len(),
                                argument_types.len()
                            ),
                        );
                    }
                    for (parameter, actual) in constructor.parameters.iter().zip(&argument_types) {
                        check_assignment(
                            context,
                            diagnostics,
                            &parameter.type_name,
                            actual,
                            line,
                            column,
                            "parent constructor argument",
                        );
                    }
                } else if !arguments.is_empty() {
                    report(
                        diagnostics,
                        Severity::Error,
                        line,
                        column,
                        format!(
                            "parent class '{parent}' has no init() constructor but arguments were given"
                        ),
                    );
                }
            }
            StatementKind::Return(value) => {
                let actual = value
                    .as_ref()
                    .map(|value| infer(context, diagnostics, value))
                    .unwrap_or_else(|| "none".to_string());
                let return_type = context.return_type.clone();
                check_assignment(
                    context,
                    diagnostics,
                    &return_type,
                    &actual,
                    line,
                    column,
                    "return value",
                );
            }
            StatementKind::Import { .. } | StatementKind::Break | StatementKind::Continue => {}
        }
        if terminates(statement) {
            unreachable = true;
        }
    }
}

/// Run whole-program static analysis and return source-ordered diagnostics.
pub fn analyze_lint(program: &Program) -> Vec<LintDiagnostic> {
    let mut diagnostics = Vec::new();
    let context = Context {
        program,
        scopes: vec![HashMap::new()],
        generic_type_names: HashSet::new(),
        return_type: "any".to_string(),
        current_line: 0,
        current_column: 0,
    };

    let mut top_level: Vec<&String> = program
        .functions
        .keys()
        .filter(|name| !name.contains('.'))
        .collect();
    top_level.sort();
    for name in top_level {
        if let Some(function) = program.functions.get(name) {
            analyze_function(&context, function, None, &mut diagnostics);
        }
    }

    let mut class_names: Vec<&String> = program.classes.keys().collect();
    class_names.sort();
    for name in class_names {
        let definition = &program.classes[name];
        for method in &definition.methods {
            analyze_method(&context, &definition.name, method, &mut diagnostics);
        }
    }
    let mut template_names: Vec<&String> = program.templates.keys().collect();
    template_names.sort();
    for name in template_names {
        let definition = &program.templates[name];
        for method in &definition.methods {
            analyze_method(&context, &definition.name, method, &mut diagnostics);
        }
    }

    diagnostics.sort_by(|left, right| {
        left.line
            .cmp(&right.line)
            .then(left.column.cmp(&right.column))
            .then_with(|| {
                let left_error = left.severity == Severity::Error;
                let right_error = right.severity == Severity::Error;
                right_error.cmp(&left_error)
            })
            .then(left.message.cmp(&right.message))
    });
    diagnostics
}

fn analyze_method(
    parent: &Context,
    class: &str,
    method: &Function,
    diagnostics: &mut Vec<LintDiagnostic>,
) {
    let mut context = parent.clone_for_function();
    context.return_type = "any".to_string();
    context.scopes.push(HashMap::new());
    context.declare(VariableInfo {
        type_name: class.to_string(),
        name: "this".to_string(),
        line: method.line,
        column: method.column,
        reads: 0,
        parameter: false,
    });
    for parameter in &method.parameters {
        context.declare(VariableInfo {
            type_name: parameter.type_name.clone(),
            name: parameter.name.clone(),
            line: method.line,
            column: method.column,
            reads: 0,
            parameter: true,
        });
    }
    analyze_statements(&mut context, &method.statements, diagnostics);
    if let Some(scope) = context.scopes.last() {
        for (name, variable) in scope {
            if name == "this" || variable.borrow().reads != 0 {
                continue;
            }
            let variable = variable.borrow();
            report(
                diagnostics,
                Severity::Warning,
                variable.line,
                variable.column,
                format!("unused method parameter or variable '{name}'"),
            );
        }
    }
}
