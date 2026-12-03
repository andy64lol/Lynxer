//! Port of Lynxer's AST optimizer — the first slice of the Rust migration.
//!
//! Mirrors `lynxer/optimizer.cpp`: fold literal-only expressions, simplify
//! constant `and`/`or`, and drop constant-condition branches. It deliberately
//! does NOT apply algebraic identities such as `x + 0 -> x`, for the same
//! reason as the C++ pass: Lynxer is dynamically typed, `+` may concatenate,
//! and arithmetic raises on non-numeric operands.

/// C ABI for the C++ host. Only diagnostic counters and pure literal folding
/// cross the boundary — no Lynxer values or AST nodes are marshalled yet.
#[no_mangle]
pub extern "C" fn lynxer_rust_optimizer_version() -> u32 {
    1
}

/// Fold an integer binary operation. Returns 1 when the operation was folded,
/// 0 on unsupported operators or overflow (the C++ pass then handles it).
#[no_mangle]
pub extern "C" fn lynxer_rust_fold_i64(
    op: u8,
    left: i64,
    right: i64,
    output: *mut i64,
) -> i32 {
    let value = match op {
        b'+' => left.checked_add(right),
        b'-' => left.checked_sub(right),
        b'*' => left.checked_mul(right),
        b'/' if right != 0 => left.checked_div(right),
        _ => None,
    };
    match value {
        Some(value) if !output.is_null() => {
            unsafe { *output = value };
            1
        }
        _ => 0,
    }
}

/// Counters for the optimization pass. Diagnostic only — `LYNXER_OPT_REPORT`
/// prints them; they never affect program output.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OptimizationStats {
    pub constant_folds: usize,
    pub short_circuits: usize,
    pub dead_branches: usize,
}

/// A deliberately small expression model, enough to exercise the pass.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    Ident(String),
    Binary { op: String, left: Box<Expr>, right: Box<Expr> },
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
}

impl Expr {
    fn as_bool(&self) -> Option<bool> {
        match self {
            Expr::Bool(value) => Some(*value),
            Expr::Int(value) => Some(*value != 0),
            Expr::Float(value) => Some(*value != 0.0),
            Expr::Str(value) => Some(!value.is_empty()),
            _ => None,
        }
    }

    fn fold(op: &str, left: &Expr, right: &Expr) -> Option<Expr> {
        match (left, right) {
            (Expr::Int(a), Expr::Int(b)) => match op {
                "+" => Some(Expr::Int(a + b)),
                "-" => Some(Expr::Int(a - b)),
                "*" => Some(Expr::Int(a * b)),
                "/" if *b != 0 => Some(Expr::Int(a / b)),
                "%" if *b != 0 => Some(Expr::Int(a % b)),
                "==" => Some(Expr::Bool(a == b)),
                "!=" => Some(Expr::Bool(a != b)),
                "<" => Some(Expr::Bool(a < b)),
                ">" => Some(Expr::Bool(a > b)),
                "<=" => Some(Expr::Bool(a <= b)),
                ">=" => Some(Expr::Bool(a >= b)),
                _ => None,
            },
            // Only literal strings are folded, and only for concatenation and
            // equality — never with a non-literal operand.
            (Expr::Str(a), Expr::Str(b)) if op == "+" => {
                Some(Expr::Str(format!("{a}{b}")))
            }
            (Expr::Str(a), Expr::Str(b)) if op == "==" => Some(Expr::Bool(a == b)),
            (Expr::Bool(a), Expr::Bool(b)) if op == "&&" => Some(Expr::Bool(*a && *b)),
            (Expr::Bool(a), Expr::Bool(b)) if op == "||" => Some(Expr::Bool(*a || *b)),
            _ => None,
        }
    }
}

/// A statement model for the branches the pass rewrites.
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Expr(Expr),
    If { cond: Expr, then_branch: Vec<Stmt>, else_branch: Vec<Stmt> },
    While { cond: Expr, body: Vec<Stmt> },
    Block(Vec<Stmt>),
}

/// Optimize an expression in place (returns a replacement when one exists).
pub fn optimize_expr(expr: Expr, stats: &mut OptimizationStats) -> Expr {
    match expr {
        Expr::Binary { op, left, right } => {
            let left = optimize_expr(*left, stats);
            let right = optimize_expr(*right, stats);
            if let Some(folded) = Expr::fold(&op, &left, &right) {
                stats.constant_folds += 1;
                return folded;
            }
            Expr::Binary { op, left: Box::new(left), right: Box::new(right) }
        }
        Expr::And(left, right) => {
            let left = optimize_expr(*left, stats);
            if let Some(false) = left.as_bool() {
                stats.short_circuits += 1;
                return Expr::Bool(false);
            }
            let right = optimize_expr(*right, stats);
            if let Some(false) = right.as_bool() {
                stats.short_circuits += 1;
                return Expr::Bool(false);
            }
            if let (Some(true), Some(true)) = (left.as_bool(), right.as_bool()) {
                stats.short_circuits += 1;
                return Expr::Bool(true);
            }
            Expr::And(Box::new(left), Box::new(right))
        }
        Expr::Or(left, right) => {
            let left = optimize_expr(*left, stats);
            if let Some(true) = left.as_bool() {
                stats.short_circuits += 1;
                return Expr::Bool(true);
            }
            let right = optimize_expr(*right, stats);
            if let Some(true) = right.as_bool() {
                stats.short_circuits += 1;
                return Expr::Bool(true);
            }
            if let (Some(false), Some(false)) = (left.as_bool(), right.as_bool()) {
                stats.short_circuits += 1;
                return Expr::Bool(false);
            }
            Expr::Or(Box::new(left), Box::new(right))
        }
        other => other,
    }
}

/// Optimize a statement list, splicing constant `if` arms and dropping
/// `while (false)` — the same rewrites as `statement->rewrite()` in C++.
pub fn optimize_statements(statements: Vec<Stmt>, stats: &mut OptimizationStats) -> Vec<Stmt> {
    let mut result = Vec::with_capacity(statements.len());
    for statement in statements {
        match statement {
            Stmt::Expr(expr) => result.push(Stmt::Expr(optimize_expr(expr, stats))),
            Stmt::Block(body) => result.push(Stmt::Block(optimize_statements(body, stats))),
            Stmt::If { cond, then_branch, else_branch } => {
                let cond = optimize_expr(cond, stats);
                match cond.as_bool() {
                    Some(true) => {
                        stats.dead_branches += 1;
                        result.extend(optimize_statements(then_branch, stats));
                    }
                    Some(false) => {
                        stats.dead_branches += 1;
                        result.extend(optimize_statements(else_branch, stats));
                    }
                    None => result.push(Stmt::If {
                        cond,
                        then_branch: optimize_statements(then_branch, stats),
                        else_branch: optimize_statements(else_branch, stats),
                    }),
                }
            }
            Stmt::While { cond, body } => {
                let cond = optimize_expr(cond, stats);
                if matches!(cond.as_bool(), Some(false)) {
                    stats.dead_branches += 1;
                    continue;
                }
                result.push(Stmt::While {
                    cond,
                    body: optimize_statements(body, stats),
                });
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binary(op: &str, a: Expr, b: Expr) -> Expr {
        Expr::Binary { op: op.to_string(), left: Box::new(a), right: Box::new(b) }
    }

    #[test]
    fn folds_literal_arithmetic_and_counts() {
        let mut stats = OptimizationStats::default();
        let result = optimize_expr(binary("+", Expr::Int(2), Expr::Int(3)), &mut stats);
        assert_eq!(result, Expr::Int(5));
        assert_eq!(stats.constant_folds, 1);
    }

    #[test]
    fn never_applies_algebraic_identities() {
        let mut stats = OptimizationStats::default();
        let result = optimize_expr(binary("+", Expr::Ident("x".into()), Expr::Int(0)), &mut stats);
        assert!(matches!(result, Expr::Binary { .. }));
        assert_eq!(stats.constant_folds, 0);
    }

    #[test]
    fn folds_strings_only_when_both_are_literals() {
        let mut stats = OptimizationStats::default();
        let result = optimize_expr(
            binary("+", Expr::Str("a".into()), Expr::Str("b".into())),
            &mut stats,
        );
        assert_eq!(result, Expr::Str("ab".into()));
        let result = optimize_expr(
            binary("+", Expr::Ident("a".into()), Expr::Str("b".into())),
            &mut stats,
        );
        assert!(matches!(result, Expr::Binary { .. }));
    }

    #[test]
    fn short_circuits_constant_boolean_ops() {
        let mut stats = OptimizationStats::default();
        let result = optimize_expr(
            Expr::And(Box::new(Expr::Bool(false)), Box::new(Expr::Ident("x".into()))),
            &mut stats,
        );
        assert_eq!(result, Expr::Bool(false));
        assert_eq!(stats.short_circuits, 1);
    }

    #[test]
    fn splices_constant_if_and_drops_dead_while() {
        let mut stats = OptimizationStats::default();
        let program = vec![
            Stmt::If {
                cond: Expr::Bool(true),
                then_branch: vec![Stmt::Expr(Expr::Int(1))],
                else_branch: vec![Stmt::Expr(Expr::Int(2))],
            },
            Stmt::While { cond: Expr::Bool(false), body: vec![Stmt::Expr(Expr::Int(3))] },
        ];
        let result = optimize_statements(program, &mut stats);
        assert_eq!(result, vec![Stmt::Expr(Expr::Int(1))]);
        assert_eq!(stats.dead_branches, 2);
    }
}
