//! Lynxer values and their rendering rules.
//!
//! Lists and tuples are immutable here: every list builtin returns a new
//! value, and the C++ interpreter never mutates a list in place either. That
//! lets the port use `Rc<Vec<Value>>` without interior mutability while
//! keeping the documented value semantics.

use std::cell::RefCell;
use std::rc::Rc;

use crate::ast::{Function, Statement};
use crate::error::Diagnostic;

#[derive(Clone, Debug)]
pub struct VargroupFieldValue {
    pub type_name: String,
    pub value: Value,
    pub constant: bool,
}

#[derive(Clone, Debug)]
pub struct EnumValue {
    pub enum_name: String,
    pub variant_name: String,
    pub fields: Vec<(String, Value)>,
}

#[derive(Clone, Debug)]
pub struct SentinelValue {
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct StructValue {
    pub type_name: String,
    pub fields: Rc<RefCell<Vec<(String, VargroupFieldValue)>>>,
}

#[derive(Clone, Debug)]
pub struct CapturedVariable {
    pub type_name: String,
    pub value: Value,
    pub constant: bool,
    pub alias_of: Option<String>,
    pub borrow_mutable: bool,
    pub borrowers: std::collections::HashSet<String>,
    pub moved: bool,
}

#[derive(Clone, Debug)]
pub struct FunctionValue {
    pub function: Function,
    pub captured: Rc<RefCell<std::collections::HashMap<String, CapturedVariable>>>,
}

#[derive(Clone, Debug)]
pub enum Value {
    None,
    Int(i64),
    UInt64(u64),
    Float(f64),
    Bool(bool),
    Str(String),
    Char(String),
    Bytes(Rc<Vec<u8>>),
    Sentinel(Rc<SentinelValue>),
    Object(Rc<()>),
    List(Rc<Vec<Value>>),
    Tuple(Rc<Vec<Value>>),
    Vargroup(Rc<RefCell<Vec<(String, VargroupFieldValue)>>>),
    Enum(Rc<EnumValue>),
    Struct(Rc<StructValue>),
    Function(Rc<FunctionValue>),
    Codeblock(Rc<Vec<Statement>>),
    /// A module namespace. The payload is the registered namespace name; the
    /// interpreter looks up its fields and functions by that name.
    Module(Rc<str>),
}

impl Value {
    pub fn type_name_owned(&self) -> String {
        match self {
            Value::Enum(value) => value.enum_name.clone(),
            Value::Struct(value) => value.type_name.clone(),
            _ => self.type_name().to_string(),
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Value::None => "none",
            Value::Int(_) => "int",
            Value::UInt64(_) => "int",
            Value::Float(_) => "float",
            Value::Bool(_) => "bool",
            Value::Str(_) => "str",
            Value::Char(_) => "char",
            Value::Bytes(_) => "bytes",
            Value::Sentinel(_) => "sentinel",
            Value::Object(_) => "object",
            Value::List(_) => "list",
            Value::Tuple(_) => "tuple",
            Value::Vargroup(_) => "vargroup",
            Value::Enum(_) => "enum",
            Value::Struct(_) => "struct",
            Value::Function(_) => "function",
            Value::Codeblock(_) => "codeblock",
            Value::Module(_) => "module",
        }
    }

    pub fn is_number(&self) -> bool {
        matches!(self, Value::Int(_) | Value::UInt64(_) | Value::Float(_))
    }

    pub fn as_number(&self, line: i32, column: i32) -> Result<f64, Diagnostic> {
        match self {
            Value::Int(value) => Ok(*value as f64),
            Value::UInt64(value) => Ok(*value as f64),
            Value::Float(value) => Ok(*value),
            _ => Err(Diagnostic::new("numeric value required", line, column)),
        }
    }

    /// `isTruthy` from runtime.cpp: none/number/bool/str/list/tuple have rules;
    /// every other value is truthy.
    pub fn is_truthy(&self) -> bool {
        match self {
            Value::None => false,
            Value::Int(value) => *value != 0,
            Value::UInt64(value) => *value != 0,
            Value::Float(value) => *value != 0.0,
            Value::Bool(value) => *value,
            Value::Str(text) => !text.is_empty(),
            Value::Char(_) => true,
            Value::Bytes(bytes) => !bytes.is_empty(),
            Value::Sentinel(_) | Value::Object(_) => true,
            Value::List(items) => !items.is_empty(),
            Value::Tuple(items) => !items.is_empty(),
            Value::Vargroup(_) => true,
            Value::Enum(_) => true,
            Value::Struct(_) => true,
            Value::Function(_) => true,
            Value::Codeblock(_) => true,
            Value::Module(_) => true,
        }
    }
}

/// `valuesEqual` from runtime.cpp: numbers compare numerically across int and
/// float; lists and tuples compare element-wise; other variants must match.
pub fn values_equal(left: &Value, right: &Value) -> bool {
    if left.is_number() && right.is_number() {
        let a = match left {
            Value::Int(value) => *value as f64,
            Value::UInt64(value) => *value as f64,
            Value::Float(value) => *value,
            _ => unreachable!("is_number guards both numeric matches"),
        };
        let b = match right {
            Value::Int(value) => *value as f64,
            Value::UInt64(value) => *value as f64,
            Value::Float(value) => *value,
            _ => unreachable!("is_number guards both numeric matches"),
        };
        return a == b;
    }
    if left.is_number() != right.is_number() {
        return false;
    }
    match (left, right) {
        (Value::None, Value::None) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Str(a), Value::Str(b)) => a == b,
        (Value::Char(a), Value::Char(b)) => a == b,
        (Value::Bytes(a), Value::Bytes(b)) => a == b,
        (Value::Sentinel(a), Value::Sentinel(b)) => Rc::ptr_eq(a, b),
        (Value::Object(a), Value::Object(b)) => Rc::ptr_eq(a, b),
        (Value::List(a), Value::List(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b.iter())
                    .all(|(left, right)| values_equal(left, right))
        }
        (Value::Tuple(a), Value::Tuple(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b.iter())
                    .all(|(left, right)| values_equal(left, right))
        }
        (Value::Vargroup(a), Value::Vargroup(b)) => Rc::ptr_eq(a, b),
        (Value::Enum(a), Value::Enum(b)) => Rc::ptr_eq(a, b),
        (Value::Struct(a), Value::Struct(b)) => Rc::ptr_eq(a, b),
        (Value::Function(a), Value::Function(b)) => Rc::ptr_eq(a, b),
        (Value::Codeblock(a), Value::Codeblock(b)) => Rc::ptr_eq(a, b),
        (Value::Module(a), Value::Module(b)) => a == b,
        _ => false,
    }
}

/// `valueToString` from runtime.cpp.
pub fn value_to_string(value: &Value) -> String {
    match value {
        Value::None => "none".to_string(),
        Value::Int(value) => value.to_string(),
        Value::UInt64(value) => value.to_string(),
        Value::Float(value) => format_float(*value),
        Value::Bool(value) => if *value { "true" } else { "false" }.to_string(),
        Value::Str(text) => text.clone(),
        Value::Char(text) => text.clone(),
        Value::Bytes(bytes) => format!("<bytes {}>", bytes.len()),
        Value::Sentinel(value) => {
            if value.name.is_empty() {
                "<sentinel>".to_string()
            } else {
                value.name.clone()
            }
        }
        Value::Object(_) => "<object>".to_string(),
        Value::Module(name) => format!("<module {}>", name),
        Value::Function(_) => "<function>".to_string(),
        Value::Codeblock(_) => "<codeblock>".to_string(),
        Value::List(items) => {
            let mut output = String::from("[");
            for (index, element) in items.iter().enumerate() {
                if index != 0 {
                    output.push_str(", ");
                }
                output.push_str(&value_to_string(element));
            }
            output.push(']');
            output
        }
        Value::Tuple(items) => {
            if items.is_empty() {
                return "()".to_string();
            }
            if items.len() == 1 {
                return format!("({},)", value_to_string(&items[0]));
            }
            let mut output = String::from("(");
            for (index, element) in items.iter().enumerate() {
                if index != 0 {
                    output.push_str(", ");
                }
                output.push_str(&value_to_string(element));
            }
            output.push(')');
            output
        }
        Value::Vargroup(fields) => {
            let fields = fields.borrow();
            let mut output = String::from("{");
            for (index, (name, field)) in fields.iter().enumerate() {
                if index != 0 {
                    output.push_str(", ");
                }
                output.push_str(name);
                output.push_str(" = ");
                output.push_str(&value_to_string(&field.value));
            }
            output.push('}');
            output
        }
        Value::Enum(value) => format!("{}.{}", value.enum_name, value.variant_name),
        Value::Struct(value) => format!("<{}>", value.type_name),
    }
}

/// `formatDouble` from runtime.cpp: `std::to_chars` general formatting.
///
/// The shortest round-trip digits are taken from Rust's `{:e}` (which is the
/// shortest scientific form), then both fixed and scientific renderings are
/// built and the shorter one wins, with fixed winning ties. That reproduces
/// `2 -> "2"`, `100.0 -> "100"`, `1000000.0 -> "1e+06"`, `123456.0 ->
/// "123456"`, `0.0001 -> "1e-04"` and `1234567890123456.0 ->
/// "1234567890123456"`.
pub fn format_float(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    let negative = value.is_sign_negative();
    let scientific_source = format!("{:e}", value.abs());
    let (mantissa, exponent) = scientific_source
        .split_once('e')
        .expect("LowerExp always has an e");
    let exponent: i32 = exponent.parse().expect("LowerExp exponent is an integer");
    let digits: String = mantissa
        .chars()
        .filter(|character| *character != '.')
        .collect();
    let fixed = render_fixed(&digits, exponent);
    let scientific = render_scientific(&digits, exponent);
    let body = if fixed.len() <= scientific.len() {
        fixed
    } else {
        scientific
    };
    if negative {
        format!("-{body}")
    } else {
        body
    }
}

fn render_fixed(digits: &str, exponent: i32) -> String {
    if exponent >= 0 {
        let integer_digits = exponent as usize + 1;
        if digits.len() > integer_digits {
            let (integer, fraction) = digits.split_at(integer_digits);
            format!("{integer}.{fraction}")
        } else {
            let mut output = String::from(digits);
            output.push_str(&"0".repeat(integer_digits - digits.len()));
            output
        }
    } else {
        let zeros = (-exponent - 1) as usize;
        format!("0.{}{}", "0".repeat(zeros), digits)
    }
}

fn render_scientific(digits: &str, exponent: i32) -> String {
    let mut output = String::new();
    output.push(digits.chars().next().expect("digits are never empty"));
    if digits.len() > 1 {
        output.push('.');
        output.push_str(&digits[1..]);
    }
    output.push('e');
    output.push(if exponent < 0 { '-' } else { '+' });
    let magnitude = exponent.unsigned_abs();
    if magnitude < 10 {
        output.push('0');
    }
    output.push_str(&magnitude.to_string());
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_match_to_chars_examples() {
        assert_eq!(format_float(2.0), "2");
        assert_eq!(format_float(0.25), "0.25");
        assert_eq!(format_float(100.0), "100");
        assert_eq!(format_float(1.0e6), "1e+06");
        assert_eq!(format_float(1.0e5), "1e+05");
        assert_eq!(format_float(123456.0), "123456");
        assert_eq!(format_float(12345.6), "12345.6");
        assert_eq!(format_float(0.0001), "1e-04");
        assert_eq!(format_float(0.00001), "1e-05");
        assert_eq!(format_float(0.001), "0.001");
        assert_eq!(format_float(1234567890123456.0), "1234567890123456");
        assert_eq!(format_float(std::f64::consts::PI), "3.141592653589793");
        assert_eq!(format_float(f64::INFINITY), "inf");
        assert_eq!(format_float(f64::NEG_INFINITY), "-inf");
        assert_eq!(format_float(f64::NAN), "nan");
        assert_eq!(format_float(-0.0), "-0");
    }

    #[test]
    fn rendering_matches_value_to_string() {
        assert_eq!(value_to_string(&Value::None), "none");
        assert_eq!(value_to_string(&Value::Bool(true)), "true");
        assert_eq!(value_to_string(&Value::Str("hi".into())), "hi");
        assert_eq!(
            value_to_string(&Value::List(Rc::new(vec![Value::Int(1), Value::Int(2)]))),
            "[1, 2]"
        );
        assert_eq!(value_to_string(&Value::Tuple(Rc::new(vec![]))), "()");
        assert_eq!(
            value_to_string(&Value::Tuple(Rc::new(vec![Value::Int(1)]))),
            "(1,)"
        );
    }

    #[test]
    fn numeric_equality_crosses_int_and_float() {
        assert!(values_equal(&Value::Int(1), &Value::Float(1.0)));
        assert!(!values_equal(&Value::Int(1), &Value::Bool(true)));
        assert!(!values_equal(
            &Value::Char("a".into()),
            &Value::Str("a".into())
        ));
    }
}
