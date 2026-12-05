//! Syntax tree for the Rust port. The shapes mirror `lynxer/ast.hpp` closely
//! enough that the remaining C++ statements (switch, try/catch, templates,
//! enums, codeblocks) can be added without restructuring this module.

use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct Program {
    pub functions: HashMap<String, Function>,
}

#[derive(Debug, Clone)]
pub struct Function {
    pub name: String,
    pub parameters: Vec<Parameter>,
    pub return_type: Option<String>,
    pub statements: Vec<Statement>,
    pub line: i32,
    pub column: i32,
}

#[derive(Debug, Clone)]
pub struct Parameter {
    pub type_name: String,
    pub name: String,
    pub default: Option<Expression>,
}

#[derive(Debug, Clone)]
pub struct Statement {
    pub kind: StatementKind,
    pub line: i32,
    pub column: i32,
}

#[derive(Debug, Clone)]
pub enum StatementKind {
    Declare {
        type_name: String,
        name: String,
        value: Expression,
        constant: bool,
    },
    Assign {
        name: String,
        value: Expression,
    },
    Expression(Expression),
    If {
        branches: Vec<(Expression, Vec<Statement>)>,
        else_body: Option<Vec<Statement>>,
    },
    While {
        condition: Expression,
        body: Vec<Statement>,
    },
    DoWhile {
        condition: Option<Expression>,
        body: Vec<Statement>,
    },
    For {
        initializer: Box<Statement>,
        condition: Expression,
        update: Box<Statement>,
        body: Vec<Statement>,
    },
    RangeFor {
        type_name: String,
        name: String,
        start: Expression,
        end: Expression,
        inclusive: bool,
        step: Option<Expression>,
        body: Vec<Statement>,
    },
    Iterate {
        count: Expression,
        body: Vec<Statement>,
    },
    Forever {
        body: Vec<Statement>,
    },
    Switch {
        value: Expression,
        cases: Vec<SwitchCase>,
    },
    Try {
        body: Vec<Statement>,
        catches: Vec<CatchClause>,
        finally: Option<Vec<Statement>>,
    },
    Break,
    Continue,
    Return(Option<Expression>),
}

#[derive(Debug, Clone)]
pub struct SwitchCase {
    /// `None` is the `default()` arm.
    pub pattern: Option<Expression>,
    pub body: Vec<Statement>,
}

#[derive(Debug, Clone)]
pub struct CatchClause {
    pub selector: CatchSelector,
    pub body: Vec<Statement>,
    pub line: i32,
    pub column: i32,
}

#[derive(Debug, Clone)]
pub enum CatchSelector {
    /// `catch { ... }` or `catch () { ... }`.
    All,
    /// `catch (str name) { ... }`.
    Bind(String),
    /// `catch (divisionByZero)` / `catch (LE015)`.
    Code(String),
}

#[derive(Debug, Clone)]
pub enum Expression {
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Char(String),
    List(Vec<Expression>),
    Tuple(Vec<Expression>),
    Interp {
        parts: Vec<InterpPart>,
        line: i32,
        column: i32,
    },
    Coerce {
        expression: Box<Expression>,
        type_name: String,
        line: i32,
        column: i32,
    },
    Variable {
        name: String,
        line: i32,
        column: i32,
    },
    Unary {
        operation: String,
        operand: Box<Expression>,
        line: i32,
        column: i32,
    },
    Binary {
        operation: String,
        left: Box<Expression>,
        right: Box<Expression>,
        line: i32,
        column: i32,
    },
    Call {
        name: String,
        arguments: Vec<Expression>,
        line: i32,
        column: i32,
    },
    Dot {
        object: Box<Expression>,
        field: String,
        line: i32,
        column: i32,
    },
}

#[derive(Debug, Clone)]
pub enum InterpPart {
    Literal(String),
    Expression(Expression),
}
