use crate::ast::{Expression, Program, Statement, StatementKind};

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub constant_folds: usize,
    pub dead_branches: usize,
    pub short_circuits: usize,
}

/// Conservative optimizer pass: constant-folds literal expressions and prunes
/// obvious dead `if` branches. Semantics-preserving for supported cases.
pub fn optimize_program(program: &mut Program) -> Stats {
    let mut stats = Stats::default();
    for function in program.functions.values_mut() {
        optimize_statements(&mut function.statements, &mut stats);
    }
    for class in program.classes.values_mut() {
        for method in &mut class.methods { optimize_statements(&mut method.statements, &mut stats); }
    }
    for template in program.templates.values_mut() {
        for method in &mut template.methods { optimize_statements(&mut method.statements, &mut stats); }
    }
    stats
}

fn optimize_statements(statements: &mut Vec<Statement>, stats: &mut Stats) {
    let mut out = Vec::with_capacity(statements.len());
    for mut stmt in statements.drain(..) {
        optimize_stmt(&mut stmt, stats);
        // dead branch pruning for if
        if let StatementKind::If { branches, else_body } = &mut stmt.kind {
            let mut new_branches = Vec::new();
            let mut became_else = None;
            for (cond, body) in branches.drain(..) {
                match &cond {
                    Expression::Bool(true) => { stats.dead_branches += 1; became_else = Some(body); break; }
                    Expression::Bool(false) => { stats.dead_branches += 1; continue; }
                    _ => new_branches.push((cond, body)),
                }
            }
            if let Some(mut body) = became_else {
                // replace whole if with its body
                optimize_statements(&mut body, stats);
                for s in body { out.push(s); }
                continue;
            }
            *branches = new_branches;
            if branches.is_empty() {
                if let Some(mut body) = else_body.take() { optimize_statements(&mut body, stats); for s in body { out.push(s); } continue; }
            }
        }
        out.push(stmt);
    }
    *statements = out;
}

fn optimize_stmt(stmt: &mut Statement, stats: &mut Stats) {
    match &mut stmt.kind {
        StatementKind::Return(Some(expr)) => fold_expr(expr, stats),
        StatementKind::Expression(expr) => fold_expr(expr, stats),
        StatementKind::If { branches, else_body } => {
            for (cond, body) in branches { fold_expr(cond, stats); optimize_statements(body, stats); }
            if let Some(body) = else_body { optimize_statements(body, stats); }
        }
        StatementKind::While { condition, body } => { fold_expr(condition, stats); optimize_statements(body, stats); }
        _ => {
            // Conservative: skip unknown variants to preserve semantics.
        }
    }
}

fn fold_expr(expr: &mut Expression, stats: &mut Stats) {
    // fold children first
    match expr {
        Expression::Unary { operand, .. } => fold_expr(operand, stats),
        Expression::Binary { left, right, .. } => { fold_expr(left, stats); fold_expr(right, stats); }
        Expression::Await { expression, .. } => fold_expr(expression, stats),
        Expression::Coerce { expression, .. } => fold_expr(expression, stats),
        Expression::Call { arguments, .. } => for a in arguments { fold_expr(a, stats); },
        Expression::New { arguments, .. } | Expression::EnumVariant { arguments, .. } => for a in arguments { fold_expr(a, stats); },
        Expression::List(items) | Expression::Tuple(items) => for i in items { fold_expr(i, stats); },
        Expression::Dot { object, .. } => fold_expr(object, stats),
        _ => {}
    }
    let replacement = match expr {
        Expression::Unary { operation, operand, .. } => match (operation.as_str(), &**operand) {
            ("-", Expression::Int(n)) => Some(Expression::Int(-*n)),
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
