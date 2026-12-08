use crate::ast::{Expression, Program, Statement, StatementKind};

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
        optimize_statements(&mut function.statements, &mut stats);
    }
    for class in program.classes.values_mut() {
        for method in &mut class.methods { optimize_statements(&mut method.statements, &mut stats); }
        for field in &mut class.fields {
            if let Some(init) = &mut field.initializer { fold_expr(init, &mut stats); }
        }
    }
    for template in program.templates.values_mut() {
        for method in &mut template.methods { optimize_statements(&mut method.statements, &mut stats); }
        for field in &mut template.fields {
            if let Some(init) = &mut field.initializer { fold_expr(init, &mut stats); }
        }
    }
    stats
}

fn optimize_statements(statements: &mut Vec<Statement>, stats: &mut Stats) {
    let mut out = Vec::with_capacity(statements.len());
    for mut stmt in statements.drain(..) {
        optimize_stmt(&mut stmt, stats);
        match &mut stmt.kind {
            StatementKind::If { branches, else_body } => {
                let mut new_branches = Vec::new();
                let mut always_taken: Option<Vec<Statement>> = None;
                for (cond, body) in branches.drain(..) {
                    match &cond {
                        // A literal `true` branch always executes when control
                        // reaches it, so the branches before it fall through to
                        // this body as their `else`. If it is the first branch
                        // the whole `if` collapses into the body below.
                        Expression::Bool(true) => {
                            stats.dead_branches += 1;
                            always_taken = Some(body);
                            break;
                        }
                        Expression::Bool(false) => {
                            stats.dead_branches += 1;
                            continue;
                        }
                        _ => new_branches.push((cond, body)),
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
                if matches!(condition, Expression::Bool(false)) {
                    stats.dead_branches += 1;
                    continue; // dead loop
                }
                let _ = body;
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
            for cb in codeblocks { optimize_statements(&mut cb.body, stats); }
        }
        StatementKind::CodeblockDeclare { body, .. } => optimize_statements(body, stats),
        StatementKind::Exec { arguments, body, .. } => {
            for a in arguments { fold_expr(a, stats); }
            if let Some(body) = body { optimize_statements(body, stats); }
        }
        StatementKind::If { branches, else_body } => {
            for (cond, body) in branches { fold_expr(cond, stats); optimize_statements(body, stats); }
            if let Some(body) = else_body { optimize_statements(body, stats); }
        }
        StatementKind::While { condition, body } => { fold_expr(condition, stats); optimize_statements(body, stats); }
        StatementKind::DoWhile { condition, body } => { if let Some(c)=condition { fold_expr(c, stats); } optimize_statements(body, stats); }
        StatementKind::For { initializer, condition, update, body } => { optimize_stmt(initializer, stats); fold_expr(condition, stats); optimize_stmt(update, stats); optimize_statements(body, stats); }
        StatementKind::RangeFor { start, end, step, body, .. } => { fold_expr(start, stats); fold_expr(end, stats); if let Some(s)=step { fold_expr(s, stats); } optimize_statements(body, stats); }
        StatementKind::Iterate { count, body } => { fold_expr(count, stats); optimize_statements(body, stats); }
        StatementKind::Forever { body } => optimize_statements(body, stats),
        StatementKind::Switch { value, cases } => { fold_expr(value, stats); for case in cases { if let Some(p)=&mut case.pattern { fold_expr(p, stats); } optimize_statements(&mut case.body, stats); } }
        StatementKind::Try { body, catches, finally } => { optimize_statements(body, stats); for c in catches { optimize_statements(&mut c.body, stats); } if let Some(f)=finally { optimize_statements(f, stats); } }
        StatementKind::Import { .. } => {}
        StatementKind::NestedFunction(func) => optimize_statements(&mut func.statements, stats),
        StatementKind::SuperConstructor { arguments, .. } => for a in arguments { fold_expr(a, stats); },
        StatementKind::Break | StatementKind::Continue => {}
        StatementKind::Return(Some(expr)) => fold_expr(expr, stats),
        StatementKind::Return(None) => {}
    }
}

fn fold_expr(expr: &mut Expression, stats: &mut Stats) {
    match expr {
        Expression::Unary { operand, .. } => fold_expr(operand, stats),
        Expression::Binary { left, right, .. } => { fold_expr(left, stats); fold_expr(right, stats); }
        Expression::Await { expression, .. } => fold_expr(expression, stats),
        Expression::Coerce { expression, .. } => fold_expr(expression, stats),
        Expression::Call { arguments, .. } => for a in arguments { fold_expr(a, stats); },
        Expression::New { arguments, .. } | Expression::EnumVariant { arguments, .. } => for a in arguments { fold_expr(a, stats); },
        Expression::List(items) | Expression::Tuple(items) => for i in items { fold_expr(i, stats); },
        Expression::Dot { object, .. } => fold_expr(object, stats),
        Expression::Vargroup(fields) => for f in fields { fold_expr(&mut f.value, stats); },
        Expression::Interp { parts, .. } => for p in parts { if let crate::ast::InterpPart::Expression(e) = p { fold_expr(e, stats); } },
        _ => {}
    }
    let replacement = match expr {
        Expression::Unary { operation, operand, .. } => match (operation.as_str(), &**operand) {
            ("-", Expression::Int(n)) => Some(Expression::Int(n.wrapping_neg())),
            ("-", Expression::Float(n)) => Some(Expression::Float(-*n)),
            ("not" | "!", Expression::Bool(b)) => Some(Expression::Bool(!*b)),
            _ => None,
        },
        Expression::Binary { operation, left, right, .. } => fold_binary(operation, left, right),
        _ => None,
    };
    if let Some(new_expr) = replacement {
        *expr = new_expr;
        stats.constant_folds += 1;
    }
}

fn fold_binary(op: &str, left: &Expression, right: &Expression) -> Option<Expression> {
    // Don't fold deprecated operators; the runtime emits deprecation warnings for them.
    if matches!(op, "==" | "!=" | "not is" | "is not") {
        return None;
    }
    match (left, right) {
        (Expression::Int(a), Expression::Int(b)) => match op {
            "+" => Some(Expression::Int(a.wrapping_add(*b))),
            "-" => Some(Expression::Int(a.wrapping_sub(*b))),
            "*" => Some(Expression::Int(a.wrapping_mul(*b))),
            "/" if *b != 0 => Some(Expression::Float((*a as f64) / (*b as f64))),
            "/%" if *b != 0 && !(*a == i64::MIN && *b == -1) => Some(Expression::Int(if (a.wrapping_rem(*b)) != 0 && ((*a ^ *b) < 0) { a.wrapping_div(*b) - 1 } else { a.wrapping_div(*b) })),
            "%" if *b != 0 && !(*a == i64::MIN && *b == -1) => Some(Expression::Int(a.wrapping_rem(*b))),
            "is" => Some(Expression::Bool(a == b)),
            "isnt" => Some(Expression::Bool(a != b)),
            "<" => Some(Expression::Bool(a < b)),
            "<=" => Some(Expression::Bool(a <= b)),
            ">" => Some(Expression::Bool(a > b)),
            ">=" => Some(Expression::Bool(a >= b)),
            _ => None,
        },
        (Expression::Float(a), Expression::Float(b)) => match op {
            "+" => Some(Expression::Float(a + b)),
            "-" => Some(Expression::Float(a - b)),
            "*" => Some(Expression::Float(a * b)),
            "/" if *b != 0.0 => Some(Expression::Float(a / b)),
            "is" => Some(Expression::Bool((*a - *b).abs() == 0.0 && a.is_sign_positive() == b.is_sign_positive())),
            "isnt" => Some(Expression::Bool(!((*a - *b).abs() == 0.0 && a.is_sign_positive() == b.is_sign_positive()))),
            "<" => Some(Expression::Bool(a < b)),
            "<=" => Some(Expression::Bool(a <= b)),
            ">" => Some(Expression::Bool(a > b)),
            ">=" => Some(Expression::Bool(a >= b)),
            _ => None,
        },
        (Expression::Bool(a), Expression::Bool(b)) => match op {
            "and" | "&&" => Some(Expression::Bool(*a && *b)),
            "or" | "||" => Some(Expression::Bool(*a || *b)),
            "is" => Some(Expression::Bool(a == b)),
            "isnt" => Some(Expression::Bool(a != b)),
            _ => None,
        },
        (Expression::Str(a), Expression::Str(b)) => match op {
            "+" => Some(Expression::Str(format!("{a}{b}"))),
            "is" => Some(Expression::Bool(a == b)),
            "isnt" => Some(Expression::Bool(a != b)),
            _ => None,
        },
        _ => None,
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
                statements,
                line: 1,
                column: 1,
            },
        );
        Program {
            functions,
            exports: HashMap::new(),
            enums: HashMap::new(),
            structs: HashMap::new(),
            templates: HashMap::new(),
            classes: HashMap::new(),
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
            StatementKind::If { branches, else_body } => {
                assert_eq!(branches.len(), 1);
                assert!(matches!(branches[0].0, Expression::Variable { .. }));
                let body = else_body.as_ref().expect("true branch should become else");
                assert!(matches!(body[0].kind, StatementKind::Expression(Expression::Int(2))));
            }
            other => panic!("expected if, got {other:?}"),
        }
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
        assert!(matches!(statements[0].kind, StatementKind::Expression(Expression::Int(7))));
    }
}
