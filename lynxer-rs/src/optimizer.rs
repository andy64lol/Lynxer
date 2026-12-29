use crate::ast::{Expression, Program, Statement, StatementKind};
use crate::ops::{apply_binary, apply_unary};
use crate::value::Value;

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub constant_folds: usize,
    pub dead_branches: usize,
    pub short_circuits: usize,
}

/// Conservative optimizer pass: constant-folds literal expressions and prunes
/// obvious dead branches. Semantics-preserving for supported cases.
pub fn optimize_program(program: &mut Program) -> Stats {
    let mut stats = Stats::default();
    for function in program.functions.values_mut() {
        optimize_function(function, &mut stats);
    }
    for class in program.classes.values_mut() {
        for method in &mut class.methods {
            optimize_statements(&mut method.statements, &mut stats);
        }
        for field in &mut class.fields {
            if let Some(init) = &mut field.initializer {
                fold_expr(init, &mut stats);
            }
        }
    }
    for template in program.templates.values_mut() {
        for method in &mut template.methods {
            optimize_statements(&mut method.statements, &mut stats);
        }
        for field in &mut template.fields {
            if let Some(init) = &mut field.initializer {
                fold_expr(init, &mut stats);
            }
        }
    }
    stats
}

fn optimize_function(function: &mut crate::ast::Function, stats: &mut Stats) {
    for parameter in &mut function.parameters {
        if let Some(default) = &mut parameter.default {
            fold_expr(default, stats);
        }
    }
    optimize_statements(&mut function.statements, stats);
}

fn optimize_statements(statements: &mut Vec<Statement>, stats: &mut Stats) {
    let mut out = Vec::with_capacity(statements.len());
    for mut stmt in statements.drain(..) {
        optimize_stmt(&mut stmt, stats);
        match &mut stmt.kind {
            StatementKind::If {
                branches,
                else_body,
            } => {
                let mut new_branches = Vec::new();
                let mut always_taken: Option<Vec<Statement>> = None;
                for (cond, body) in branches.drain(..) {
                    // A truthy literal branch always executes when control
                    // reaches it, so the branches before it fall through to
                    // this body as their `else`. If it is the first branch the
                    // whole `if` collapses into the body below. A falsy literal
                    // branch can never run. This mirrors the C++ rewrite, which
                    // uses `isTruthy` rather than only matching `true`/`false`.
                    match literal_value(&cond) {
                        Some(value) if value.is_truthy() => {
                            stats.dead_branches += 1;
                            always_taken = Some(body);
                            break;
                        }
                        Some(_) => {
                            stats.dead_branches += 1;
                            continue;
                        }
                        None => new_branches.push((cond, body)),
                    }
                }
                if let Some(body) = always_taken {
                    // A literal `true` makes any original `else` unreachable.
                    *else_body = Some(body);
                }
                if new_branches.is_empty() {
                    if let Some(mut body) = else_body.take() {
                        optimize_statements(&mut body, stats);
                        for s in body {
                            out.push(s);
                        }
                        continue;
                    }
                    // empty if, drop
                    continue;
                }
                *branches = new_branches;
            }
            StatementKind::While { condition, body } => {
                if literal_value(condition).is_some_and(|value| !value.is_truthy()) {
                    stats.dead_branches += 1;
                    continue; // dead loop
                }
                let _ = body;
            }
            StatementKind::Iterate {
                count: Expression::Int(value),
                body,
            } if *value <= 0 => {
                // `iterate (n)` with a non-positive literal count never runs.
                stats.dead_branches += 1;
                let _ = body;
                continue;
            }
            _ => {}
        }
        out.push(stmt);
    }
    *statements = out;
}

fn optimize_stmt(stmt: &mut Statement, stats: &mut Stats) {
    match &mut stmt.kind {
        StatementKind::Declare { value, .. } => fold_expr(value, stats),
        StatementKind::SharedDeclare { .. } => {}
        StatementKind::Assign { value, .. } => fold_expr(value, stats),
        StatementKind::FieldAssign { value, .. } => fold_expr(value, stats),
        StatementKind::Expression(expr) => fold_expr(expr, stats),
        StatementKind::CallWithCodeblocks { call, codeblocks } => {
            fold_expr(call, stats);
            for cb in codeblocks {
                optimize_statements(&mut cb.body, stats);
            }
        }
        StatementKind::CodeblockDeclare { body, .. } => optimize_statements(body, stats),
        StatementKind::Exec {
            arguments, body, ..
        } => {
            for a in arguments {
                fold_expr(a, stats);
            }
            if let Some(body) = body {
                optimize_statements(body, stats);
            }
        }
        StatementKind::If {
            branches,
            else_body,
        } => {
            for (cond, body) in branches {
                fold_expr(cond, stats);
                optimize_statements(body, stats);
            }
            if let Some(body) = else_body {
                optimize_statements(body, stats);
            }
        }
        StatementKind::While { condition, body } => {
            fold_expr(condition, stats);
            optimize_statements(body, stats);
        }
        StatementKind::DoWhile { condition, body } => {
            if let Some(c) = condition {
                fold_expr(c, stats);
            }
            optimize_statements(body, stats);
        }
        StatementKind::For {
            initializer,
            condition,
            update,
            body,
        } => {
            optimize_stmt(initializer, stats);
            fold_expr(condition, stats);
            optimize_stmt(update, stats);
            optimize_statements(body, stats);
        }
        StatementKind::RangeFor {
            start,
            end,
            step,
            body,
            ..
        } => {
            fold_expr(start, stats);
            fold_expr(end, stats);
            if let Some(s) = step {
                fold_expr(s, stats);
            }
            optimize_statements(body, stats);
        }
        StatementKind::Iterate { count, body } => {
            fold_expr(count, stats);
            optimize_statements(body, stats);
        }
        StatementKind::Forever { body } => optimize_statements(body, stats),
        StatementKind::Switch { value, cases } => {
            fold_expr(value, stats);
            for case in cases {
                if let Some(p) = &mut case.pattern {
                    fold_expr(p, stats);
                }
                optimize_statements(&mut case.body, stats);
            }
        }
        StatementKind::Try {
            body,
            catches,
            finally,
        } => {
            optimize_statements(body, stats);
            for c in catches {
                optimize_statements(&mut c.body, stats);
            }
            if let Some(f) = finally {
                optimize_statements(f, stats);
            }
        }
        StatementKind::Import { .. } => {}
        StatementKind::NestedFunction(func) => optimize_function(func, stats),
        StatementKind::SuperConstructor { arguments, .. } => {
            for a in arguments {
                fold_expr(a, stats);
            }
        }
        StatementKind::Break | StatementKind::Continue => {}
        StatementKind::Return(Some(expr)) => fold_expr(expr, stats),
        StatementKind::Return(None) => {}
    }
}

fn fold_expr(expr: &mut Expression, stats: &mut Stats) {
    match expr {
        Expression::Unary { operand, .. } => fold_expr(operand, stats),
        Expression::Binary { left, right, .. } => {
            fold_expr(left, stats);
            fold_expr(right, stats);
        }
        Expression::Await { expression, .. } => fold_expr(expression, stats),
        Expression::Coerce { expression, .. } => fold_expr(expression, stats),
        Expression::Call { arguments, .. } => {
            for a in arguments {
                fold_expr(a, stats);
            }
        }
        Expression::New { arguments, .. } | Expression::EnumVariant { arguments, .. } => {
            for a in arguments {
                fold_expr(a, stats);
            }
        }
        Expression::List(items) | Expression::Tuple(items) => {
            for i in items {
                fold_expr(i, stats);
            }
        }
        Expression::Dot { object, .. } => fold_expr(object, stats),
        Expression::Vargroup(fields) => {
            for f in fields {
                fold_expr(&mut f.value, stats);
            }
        }
        Expression::Interp { parts, .. } => {
            for p in parts {
                if let crate::ast::InterpPart::Expression(e) = p {
                    fold_expr(e, stats);
                }
            }
        }
        _ => {}
    }
    let replacement = match expr {
        Expression::Unary {
            operation, operand, ..
        } => fold_unary(operation, operand),
        Expression::Binary {
            operation,
            left,
            right,
            ..
        } => fold_binary(operation, left, right),
        _ => None,
    };
    if let Some(new_expr) = replacement {
        *expr = new_expr;
        stats.constant_folds += 1;
    }
}

/// Deprecated spellings must reach the runtime so it still emits the LE012
/// warning; folding them here would silently drop that warning. Mirrors
/// `warn_deprecated_operator` in `interp.rs`.
fn is_deprecated_binary(op: &str) -> bool {
    matches!(
        op,
        "==" | "!="
            | "not is"
            | "&&"
            | "||"
            | "!&&"
            | "!||"
            | "&"
            | "|"
            | "^"
            | "!&"
            | "!|"
            | "!^"
            | "<<"
            | ">>"
    )
}

fn literal_value(expr: &Expression) -> Option<Value> {
    match expr {
        Expression::Int(value) => Some(Value::Int(*value)),
        Expression::Float(value) => Some(Value::Float(*value)),
        Expression::Bool(value) => Some(Value::Bool(*value)),
        Expression::Str(value) => Some(Value::Str(value.clone())),
        Expression::Char(value) => Some(Value::Char(value.clone())),
        Expression::None => Some(Value::None),
        // UInt64 literals are intentionally excluded: the runtime's unary
        // handling treats them specially, matching the C++ `foldableLiteral`.
        _ => None,
    }
}

fn value_to_expr(value: &Value) -> Option<Expression> {
    match value {
        Value::Int(value) => Some(Expression::Int(*value)),
        Value::Float(value) => Some(Expression::Float(*value)),
        Value::Bool(value) => Some(Expression::Bool(*value)),
        Value::Str(value) => Some(Expression::Str(value.clone())),
        Value::Char(value) => Some(Expression::Char(value.clone())),
        Value::None => Some(Expression::None),
        _ => None,
    }
}

/// Deprecated unary spellings must reach the runtime so it still emits the
/// LE012 warning; folding them here would silently drop that warning.
fn is_deprecated_unary(op: &str) -> bool {
    matches!(op, "!!" | "~" | "bitnot")
}

fn fold_unary(op: &str, operand: &Expression) -> Option<Expression> {
    if is_deprecated_unary(op) {
        return None;
    }
    let value = literal_value(operand)?;
    // Negating i64::MIN is signed overflow; leave it to the runtime to raise.
    if op == "-" && matches!(value, Value::Int(i64::MIN)) {
        return None;
    }
    match apply_unary(op, value, 0, 0) {
        Ok(value) => value_to_expr(&value),
        // A literal-only operation that raises stays a runtime error.
        Err(_) => None,
    }
}

fn fold_binary(op: &str, left: &Expression, right: &Expression) -> Option<Expression> {
    // `and`/`or` short-circuit in the runtime, so a literal left operand that
    // decides the result can be folded even when the right side is dynamic.
    // The C++ pass handles the deprecated `&&`/`||` spellings here too, before
    // the deprecation guard, so folding them drops the warning exactly like C++.
    let is_and = matches!(op, "and" | "&&");
    let is_or = matches!(op, "or" | "||");
    if is_and || is_or {
        let left_value = literal_value(left)?;
        let decides = (is_and && !left_value.is_truthy()) || (is_or && left_value.is_truthy());
        if decides {
            return Some(Expression::Bool(is_or));
        }
        // With both literals the result is the truthiness of the right side,
        // exactly like `applyBinary`'s `and`/`or` handling.
        let right_value = literal_value(right)?;
        return Some(Expression::Bool(right_value.is_truthy()));
    }

    // Don't fold other deprecated operators; the runtime emits deprecation
    // warnings for them.
    if is_deprecated_binary(op) {
        return None;
    }

    // Integer exponentiation can overflow (signed UB) or loop for a very long
    // time; leave it to the runtime, matching the C++ pass.
    if op == "**" && matches!(left, Expression::Int(_)) && matches!(right, Expression::Int(_)) {
        return None;
    }

    // Use the runtime's own operator implementation so folding agrees with
    // evaluation for every literal type (mixed int/float, strings, bitwise).
    let left_value = literal_value(left)?;
    let right_value = literal_value(right)?;
    match apply_binary(op, left_value, right_value, 0, 0) {
        Ok(value) => value_to_expr(&value),
        // A literal-only operation that raises stays a runtime error.
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Function;
    use std::collections::HashMap;

    fn expr_stmt(value: i64) -> Statement {
        Statement {
            kind: StatementKind::Expression(Expression::Int(value)),
            line: 1,
            column: 1,
        }
    }

    fn if_stmt(branches: Vec<(Expression, Vec<Statement>)>) -> Statement {
        Statement {
            kind: StatementKind::If {
                branches,
                else_body: None,
            },
            line: 1,
            column: 1,
        }
    }

    fn program_with(statements: Vec<Statement>) -> Program {
        let mut functions = HashMap::new();
        functions.insert(
            "main".to_string(),
            Function {
                name: "main".to_string(),
                parameters: Vec::new(),
                codeblock_parameters: Vec::new(),
                return_type: None,
                export_signature: None,
                requires: Vec::new(),
                ensures: Vec::new(),
                generic_constraints: Vec::new(),
                statements,
                line: 1,
                column: 1,
            },
        );
        Program {
            functions,
            function_order: vec!["main".to_string()],
            exports: HashMap::new(),
            enums: HashMap::new(),
            structs: HashMap::new(),
            templates: HashMap::new(),
            classes: HashMap::new(),
            type_aliases: HashMap::new(),
        }
    }

    fn variable(name: &str) -> Expression {
        Expression::Variable {
            name: name.to_string(),
            line: 1,
            column: 1,
        }
    }

    #[test]
    fn literal_true_elif_becomes_else_without_dropping_earlier_branches() {
        // `if (c) {1} elif (true) {2}` must keep the `c` branch and use the
        // always-true branch as its else, rather than discarding `c`.
        let mut program = program_with(vec![if_stmt(vec![
            (variable("c"), vec![expr_stmt(1)]),
            (Expression::Bool(true), vec![expr_stmt(2)]),
        ])]);
        optimize_program(&mut program);
        let statements = &program.functions["main"].statements;
        assert_eq!(statements.len(), 1, "if should be retained");
        match &statements[0].kind {
            StatementKind::If {
                branches,
                else_body,
            } => {
                assert_eq!(branches.len(), 1);
                assert!(matches!(branches[0].0, Expression::Variable { .. }));
                let body = else_body.as_ref().expect("true branch should become else");
                assert!(matches!(
                    body[0].kind,
                    StatementKind::Expression(Expression::Int(2))
                ));
            }
            other => panic!("expected if, got {other:?}"),
        }
    }

    #[test]
    fn float_negative_zero_equality_matches_runtime() {
        // `0.0 is -0.0` is true at runtime (numeric equality), so the fold must
        // agree instead of comparing sign bits.
        let mut stats = Stats::default();
        let mut expr = Expression::Binary {
            operation: "is".to_string(),
            left: Box::new(Expression::Float(0.0)),
            right: Box::new(Expression::Float(-0.0)),
            line: 1,
            column: 1,
        };
        fold_expr(&mut expr, &mut stats);
        assert!(
            matches!(expr, Expression::Bool(true)),
            "expected folded true, got {expr:?}"
        );
    }

    #[test]
    fn non_positive_iterate_is_dropped() {
        for count in [0, -1, -5] {
            let mut program = program_with(vec![Statement {
                kind: StatementKind::Iterate {
                    count: Expression::Int(count),
                    body: vec![expr_stmt(1)],
                },
                line: 1,
                column: 1,
            }]);
            optimize_program(&mut program);
            assert!(
                program.functions["main"].statements.is_empty(),
                "iterate({count}) should be removed"
            );
        }
    }

    #[test]
    fn falsy_literal_if_branches_are_dropped() {
        for condition in [
            Expression::Int(0),
            Expression::Float(0.0),
            Expression::Str(String::new()),
            Expression::None,
        ] {
            let mut program = program_with(vec![if_stmt(vec![(condition, vec![expr_stmt(1)])])]);
            optimize_program(&mut program);
            assert!(
                program.functions["main"].statements.is_empty(),
                "falsy literal if should be removed"
            );
        }
    }

    #[test]
    fn truthy_literal_if_collapses_to_body() {
        for condition in [Expression::Int(1), Expression::Str("x".to_string())] {
            let mut program = program_with(vec![if_stmt(vec![(condition, vec![expr_stmt(9)])])]);
            optimize_program(&mut program);
            let statements = &program.functions["main"].statements;
            assert_eq!(statements.len(), 1);
            assert!(matches!(
                statements[0].kind,
                StatementKind::Expression(Expression::Int(9))
            ));
        }
    }

    #[test]
    fn falsy_literal_while_is_dropped() {
        for condition in [Expression::Bool(false), Expression::Int(0)] {
            let mut program = program_with(vec![Statement {
                kind: StatementKind::While {
                    condition,
                    body: vec![expr_stmt(1)],
                },
                line: 1,
                column: 1,
            }]);
            optimize_program(&mut program);
            assert!(program.functions["main"].statements.is_empty());
        }
    }

    #[test]
    fn not_folds_over_non_boolean_literals() {
        let mut stats = Stats::default();
        let mut expr = Expression::Unary {
            operation: "not".to_string(),
            operand: Box::new(Expression::Int(0)),
            line: 1,
            column: 1,
        };
        fold_expr(&mut expr, &mut stats);
        assert!(matches!(expr, Expression::Bool(true)), "got {expr:?}");
    }

    #[test]
    fn function_defaults_are_folded() {
        let mut function = Function {
            name: "main".to_string(),
            parameters: vec![crate::ast::Parameter {
                type_name: "int".to_string(),
                name: "value".to_string(),
                default: Some(Expression::Binary {
                    operation: "+".to_string(),
                    left: Box::new(Expression::Int(1)),
                    right: Box::new(Expression::Int(2)),
                    line: 1,
                    column: 1,
                }),
                infers_generic_type: false,
            }],
            codeblock_parameters: Vec::new(),
            return_type: None,
            export_signature: None,
            requires: Vec::new(),
            ensures: Vec::new(),
            generic_constraints: Vec::new(),
            statements: Vec::new(),
            line: 1,
            column: 1,
        };
        let mut stats = Stats::default();
        optimize_function(&mut function, &mut stats);
        assert!(matches!(
            function.parameters[0].default,
            Some(Expression::Int(3))
        ));
    }

    #[test]
    fn deprecated_short_circuit_spellings_fold_like_cpp() {
        let mut stats = Stats::default();
        let mut expr = Expression::Binary {
            operation: "&&".to_string(),
            left: Box::new(Expression::Bool(false)),
            right: Box::new(variable("side_effect")),
            line: 1,
            column: 1,
        };
        fold_expr(&mut expr, &mut stats);
        assert!(matches!(expr, Expression::Bool(false)), "got {expr:?}");

        let mut both = Expression::Binary {
            operation: "||".to_string(),
            left: Box::new(Expression::Int(1)),
            right: Box::new(Expression::Int(0)),
            line: 1,
            column: 1,
        };
        fold_expr(&mut both, &mut stats);
        assert!(matches!(both, Expression::Bool(true)), "got {both:?}");
    }

    #[test]
    fn leading_literal_true_collapses_to_body() {
        let mut program = program_with(vec![if_stmt(vec![
            (Expression::Bool(true), vec![expr_stmt(7)]),
            (variable("c"), vec![expr_stmt(8)]),
        ])]);
        optimize_program(&mut program);
        let statements = &program.functions["main"].statements;
        assert_eq!(statements.len(), 1);
        assert!(matches!(
            statements[0].kind,
            StatementKind::Expression(Expression::Int(7))
        ));
    }
}
