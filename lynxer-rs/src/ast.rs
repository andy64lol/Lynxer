//! Syntax tree for the Rust port. The shapes mirror `lynxer/ast.hpp` closely
//! enough that the remaining C++ statements (templates, enums, codeblocks)
//! can be added without restructuring this module.

use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct Program {
    pub functions: HashMap<String, Function>,
    /// Top-level functions in source declaration order (exports keep this order).
    pub function_order: Vec<String>,
    pub exports: HashMap<String, ExportSignature>,
    pub enums: HashMap<String, EnumDefinition>,
    pub structs: HashMap<String, StructDefinition>,
    pub templates: HashMap<String, TemplateDefinition>,
    pub classes: HashMap<String, ClassDefinition>,
    pub type_aliases: HashMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportType {
    Int64,
    Float64,
    CString,
    Bytes,
    Void,
}

#[derive(Debug, Clone)]
pub struct ExportSignature {
    pub parameters: Vec<ExportType>,
    pub return_type: ExportType,
}

#[derive(Debug, Clone)]
pub struct ClassDefinition {
    pub name: String,
    pub parent: Option<String>,
    pub fields: Vec<ClassField>,
    pub methods: Vec<Function>,
}

#[derive(Debug, Clone)]
pub struct ClassField {
    pub type_name: String,
    pub name: String,
    pub constant: bool,
    pub initializer: Option<Expression>,
}

#[derive(Debug, Clone)]
pub struct TemplateDefinition {
    pub name: String,
    pub parent: Option<String>,
    pub parameters: Vec<EnumField>,
    pub fields: Vec<ClassField>,
    pub methods: Vec<Function>,
}

#[derive(Debug, Clone)]
pub struct StructGenericParam {
    pub type_name: String,
    pub binds_field: String,
}

#[derive(Debug, Clone)]
pub struct StructDefinition {
    pub name: String,
    pub fields: Vec<EnumField>,
    pub methods: Vec<Function>,
    pub generic_params: Vec<StructGenericParam>,
}

#[derive(Debug, Clone)]
pub struct EnumGenericParam {
    pub type_name: String,
    pub binds_field: String,
}

#[derive(Debug, Clone)]
pub struct EnumDefinition {
    pub name: String,
    pub variants: Vec<EnumVariant>,
    pub generic_params: Vec<EnumGenericParam>,
}

#[derive(Debug, Clone)]
pub struct EnumVariant {
    pub name: String,
    pub fields: Vec<EnumField>,
}

#[derive(Debug, Clone)]
pub struct EnumField {
    pub type_name: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct ContractClause {
    pub expression: Expression,
    pub line: i32,
    pub column: i32,
}

#[derive(Debug, Clone)]
pub struct GenericConstraint {
    pub type_name: String,
    pub constraint: String,
}

#[derive(Debug, Clone)]
pub struct Function {
    pub name: String,
    pub parameters: Vec<Parameter>,
    pub codeblock_parameters: Vec<String>,
    pub return_type: Option<String>,
    pub export_signature: Option<String>,
    pub requires: Vec<ContractClause>,
    pub ensures: Vec<ContractClause>,
    pub generic_constraints: Vec<GenericConstraint>,
    pub statements: Vec<Statement>,
    pub line: i32,
    pub column: i32,
}

#[derive(Debug, Clone)]
pub struct Parameter {
    pub type_name: String,
    pub name: String,
    pub default: Option<Expression>,
    pub infers_generic_type: bool,
}

#[derive(Debug, Clone)]
pub struct VargroupField {
    pub type_name: String,
    pub name: String,
    pub value: Expression,
    pub constant: bool,
    pub line: i32,
    pub column: i32,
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
    SharedDeclare {
        type_name: String,
        name: String,
        source: String,
    },
    Assign {
        name: String,
        value: Expression,
    },
    FieldAssign {
        type_name: Option<String>,
        path: Vec<String>,
        operation: String,
        value: Expression,
    },
    Expression(Expression),
    CallWithCodeblocks {
        call: Expression,
        codeblocks: Vec<CodeblockArgument>,
    },
    CodeblockDeclare {
        name: String,
        body: Vec<Statement>,
    },
    Exec {
        arguments: Vec<Expression>,
        block_name: Option<String>,
        body: Option<Vec<Statement>>,
    },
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
    Import {
        path: String,
        alias: Option<String>,
        all: bool,
    },
    /// A function declared inside another function. It is registered under a
    /// dotted qualified name (`parent.child`) and shares the caller's frames.
    NestedFunction(Function),
    SuperConstructor {
        parent: String,
        arguments: Vec<Expression>,
    },
    Break,
    Continue,
    Return(Option<Expression>),
}

#[derive(Debug, Clone)]
pub struct CodeblockArgument {
    pub name: Option<String>,
    pub body: Vec<Statement>,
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
    Await {
        expression: Box<Expression>,
        line: i32,
        column: i32,
    },
    Bool(bool),
    Int(i64),
    UInt64(u64),
    Float(f64),
    Str(String),
    Char(String),
    List(Vec<Expression>),
    Tuple(Vec<Expression>),
    Vargroup(Vec<VargroupField>),
    EnumVariant {
        enum_name: String,
        variant_name: String,
        arguments: Vec<Expression>,
        line: i32,
        column: i32,
    },
    New {
        type_name: String,
        arguments: Vec<Expression>,
        line: i32,
        column: i32,
    },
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
    Exists {
        type_name: String, // empty => no type check
        name: String,
        line: i32,
        column: i32,
    },
    ExistsExpr {
        target: Box<Expression>,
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
