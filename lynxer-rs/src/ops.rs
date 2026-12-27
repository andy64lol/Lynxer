//! Binary and unary operators. This is a direct port of `lynxer/ops.cpp`,
//! including its error text and integer-only operations.

use crate::error::Diagnostic;
use crate::value::{value_to_string, values_equal, Value};
use std::rc::Rc;

fn require_numbers(
    left: &Value,
    right: &Value,
    operation: &str,
    line: i32,
    column: i32,
) -> Result<(), Diagnostic> {
    if !left.is_number() || !right.is_number() {
        return Err(Diagnostic::new(
            format!("numeric operands required for '{operation}'"),
            line,
            column,
        ));
    }
    Ok(())
}

fn require_integers(
    left: &Value,
    right: &Value,
    operation: &str,
    line: i32,
    column: i32,
) -> Result<(i64, i64), Diagnostic> {
    match (left, right) {
        (Value::Int(left), Value::Int(right)) => Ok((*left, *right)),
        _ => Err(Diagnostic::new(
            format!("'{operation}' requires integer operands"),
            line,
            column,
        )),
    }
}

fn floor_divide(left: i64, right: i64) -> i64 {
    let quotient = left.wrapping_div(right);
    let remainder = left.wrapping_rem(right);
    if remainder != 0 && ((right > 0) != (remainder > 0)) {
        quotient.wrapping_sub(1)
    } else {
        quotient
    }
}

fn integer_power(base: i64, exponent: i64) -> i64 {
    let mut result: i64 = 1;
    let negative = exponent < 0;
    let mut remaining = exponent.unsigned_abs();
    let mut value = base as u64;
    while remaining > 0 {
        if remaining & 1 != 0 {
            result = result.wrapping_mul(value as i64);
        }
        value = value.wrapping_mul(value);
        remaining >>= 1;
    }
    if negative {
        if result == 0 {
            0
        } else {
            1 / result
        }
    } else {
        result
    }
}

/// `binOpFromString` plus `applyBinary` from ops.cpp.
fn simd_binary(op:&str, left:&Value, right:&Value, line:i32, column:i32) -> Option<Result<Value, Diagnostic>> {
    let (lt, lv) = if let Value::Struct(s)=left { let tn=s.type_name.clone(); let mut lanes=None; for (n,f) in s.fields.borrow().iter(){ if n=="__lanes__" { if let Value::List(v)=&f.value { lanes=Some(v.as_ref().clone()); } } } (tn, lanes?) } else { return None; };
    let (rt, rv) = if let Value::Struct(s)=right { let tn=s.type_name.clone(); let mut lanes=None; for (n,f) in s.fields.borrow().iter(){ if n=="__lanes__" { if let Value::List(v)=&f.value { lanes=Some(v.as_ref().clone()); } } } (tn, lanes?) } else { return None; };
    if lt!=rt { return Some(Err(Diagnostic::new("SIMD operands must have same type".to_string(), line, column))); }
    if lv.len()!=rv.len() { return Some(Err(Diagnostic::new("SIMD lane count mismatch".to_string(), line, column))); }
    let is_float = lt.starts_with("float");
    let is_cmp = matches!(op, "<" | "<=" | ">" | ">=" | "==" | "is" | "!=" | "isnt");
    let mut out=Vec::new();
    for i in 0..lv.len() {
        let a = match lv[i].as_number(line,column){Ok(v)=>v,Err(e)=>return Some(Err(e))};
        let b = match rv[i].as_number(line,column){Ok(v)=>v,Err(e)=>return Some(Err(e))};
        let v = match op {
            "+"=> if is_float { Value::Float(a+b) } else { Value::Int((a+b) as i64) },
            "-"=> if is_float { Value::Float(a-b) } else { Value::Int((a-b) as i64) },
            "*"=> if is_float { Value::Float(a*b) } else { Value::Int((a*b) as i64) },
            "/"=>{ if b==0.0 { return Some(Err(Diagnostic::new("division by zero".to_string(), line, column))); } if is_float { Value::Float(a/b) } else { Value::Int((a/b) as i64) } },
            "<" => Value::Int(if a < b {1} else {0}),
            "<=" => Value::Int(if a <= b {1} else {0}),
            ">" => Value::Int(if a > b {1} else {0}),
            ">=" => Value::Int(if a >= b {1} else {0}),
            "==" | "is" => Value::Int(if a == b {1} else {0}),
            "!=" | "isnt" => Value::Int(if a != b {1} else {0}),
            _=> return None
        };
        out.push(v);
    }
    let out_type = if is_cmp {
        match lt.as_str() { "float32x4" => "int32x4".to_string(), "float64x2" => "int64x2".to_string(), _ => lt.clone() }
    } else { lt.clone() };
    let sv = Value::Struct(std::rc::Rc::new(crate::value::StructValue { type_name: out_type, fields: std::rc::Rc::new(std::cell::RefCell::new(vec![
        ("__lanes__".to_string(), crate::value::VargroupFieldValue { type_name: "list".to_string(), value: Value::List(std::rc::Rc::new(out)), constant: false })
    ])) }));
    Some(Ok(sv))
}

pub fn apply_binary(
    operation: &str,
    left: Value,
    right: Value,
    line: i32,
    column: i32,
) -> Result<Value, Diagnostic> {
    // Keyword and symbol spellings share a target operation.
    let canonical = canonical_binary(operation);
    if matches!(canonical, "+"|"-"|"*"|"/"|"<"|"<="|">"|">="|"is"|"isnt"|"=="|"!=") {
        if let Some(r) = simd_binary(canonical, &left, &right, line, column) { return r; }
    }
    match canonical {
        "+" => {
            if let (Value::Bytes(left_bytes), Value::Bytes(right_bytes)) = (&left, &right) {
                let mut joined = (**left_bytes).clone();
                joined.extend(right_bytes.iter().copied());
                return Ok(Value::Bytes(Rc::new(joined)));
            }
            if matches!(left, Value::Str(_) | Value::Char(_))
                || matches!(right, Value::Str(_) | Value::Char(_))
            {
                return Ok(Value::Str(format!(
                    "{}{}",
                    value_to_string(&left),
                    value_to_string(&right)
                )));
            }
            require_numbers(&left, &right, "+", line, column)?;
            if let (Value::Int(a), Value::Int(b)) = (&left, &right) {
                return Ok(Value::Int(a.wrapping_add(*b)));
            }
            Ok(Value::Float(
                left.as_number(line, column)? + right.as_number(line, column)?,
            ))
        }
        "-" | "*" | "/" => {
            let symbol = canonical;
            require_numbers(&left, &right, symbol, line, column)?;
            if canonical == "/" && right.as_number(line, column)? == 0.0 {
                return Err(Diagnostic::new("division by zero", line, column));
            }
            if canonical != "/" {
                if let (Value::Int(a), Value::Int(b)) = (&left, &right) {
                    return Ok(Value::Int(if canonical == "-" {
                        a.wrapping_sub(*b)
                    } else {
                        a.wrapping_mul(*b)
                    }));
                }
            }
            let a = left.as_number(line, column)?;
            let b = right.as_number(line, column)?;
            Ok(Value::Float(match canonical {
                "-" => a - b,
                "*" => a * b,
                _ => a / b,
            }))
        }
        "%" => {
            let (a, b) = require_integers(&left, &right, "%", line, column)?;
            if b == 0 {
                return Err(Diagnostic::new("division by zero", line, column));
            }
            Ok(Value::Int(a.wrapping_rem(b)))
        }
        "&" | "|" | "^" => {
            let (a, b) = require_integers(&left, &right, canonical, line, column)?;
            Ok(Value::Int(match canonical {
                "&" => a & b,
                "|" => a | b,
                _ => a ^ b,
            }))
        }
        "!&" | "!^" | "!|" => {
            let (a, b) = require_integers(&left, &right, canonical, line, column)?;
            Ok(Value::Int(match canonical {
                "!&" => !(a & b),
                "!^" => !(a ^ b),
                _ => !(a | b),
            }))
        }
        "<<" | ">>" => {
            let (a, b) = require_integers(&left, &right, canonical, line, column)?;
            if !(0..64).contains(&b) {
                return Err(Diagnostic::new(
                    "shift count must be in range 0..63",
                    line,
                    column,
                ));
            }
            Ok(Value::Int(if canonical == "<<" {
                a.wrapping_shl(b as u32)
            } else {
                a >> b
            }))
        }
        "**" => {
            require_numbers(&left, &right, "**", line, column)?;
            if let (Value::Int(a), Value::Int(b)) = (&left, &right) {
                if *b < 0 {
                    return Ok(Value::Float((*a as f64).powf(*b as f64)));
                }
                return Ok(Value::Int(integer_power(*a, *b)));
            }
            Ok(Value::Float(
                left.as_number(line, column)?
                    .powf(right.as_number(line, column)?),
            ))
        }
        "/%" => {
            let (a, b) = require_integers(&left, &right, "/%", line, column)?;
            if b == 0 {
                return Err(Diagnostic::new("division by zero", line, column));
            }
            Ok(Value::Int(floor_divide(a, b)))
        }
        "!&&" | "!||" | "xor" | "xnor" => {
            let a = left.is_truthy();
            let b = right.is_truthy();
            Ok(Value::Bool(match canonical {
                "!&&" => !(a && b),
                "!||" => !(a || b),
                "xor" => a != b,
                _ => a == b,
            }))
        }
        "is" | "isnt" => {
            let equal = values_equal(&left, &right);
            Ok(Value::Bool(if canonical == "is" { equal } else { !equal }))
        }
        "<" | "<=" | ">" | ">=" => {
            if let (Value::Str(a), Value::Str(b)) = (&left, &right) {
                return Ok(Value::Bool(match canonical {
                    "<" => a < b,
                    "<=" => a <= b,
                    ">" => a > b,
                    _ => a >= b,
                }));
            }
            require_numbers(&left, &right, canonical, line, column)?;
            let a = left.as_number(line, column)?;
            let b = right.as_number(line, column)?;
            Ok(Value::Bool(match canonical {
                "<" => a < b,
                "<=" => a <= b,
                ">" => a > b,
                _ => a >= b,
            }))
        }
        _ => Err(Diagnostic::new(
            format!("unsupported binary operator '{operation}'"),
            line,
            column,
        )),
    }
}

fn canonical_binary(operation: &str) -> &str {
    match operation {
        "==" => "is",
        "!=" | "not is" => "isnt",
        "!&&" | "nand" => "!&&",
        "!||" | "nor" => "!||",
        "xor" | "xnor" => operation,
        "&" | "bitand" => "&",
        "|" | "bitor" => "|",
        "^" | "bitxor" => "^",
        "!&" | "bitnand" => "!&",
        "!^" | "bitxnor" => "!^",
        "!|" | "bitnor" => "!|",
        "<<" | "bitleft" => "<<",
        ">>" | "bitright" => ">>",
        other => other,
    }
}

pub fn apply_unary(
    operation: &str,
    value: Value,
    line: i32,
    column: i32,
) -> Result<Value, Diagnostic> {
    match operation {
        "not" | "!!" => Ok(Value::Bool(!value.is_truthy())),
        "~" | "bitnot" => match value {
            Value::Int(integer) => Ok(Value::Int(!integer)),
            _ => Err(Diagnostic::new(
                format!("'{operation}' requires an integer operand"),
                line,
                column,
            )),
        },
        "-" => match value {
            Value::Int(integer) => Ok(Value::Int(integer.wrapping_neg())),
            Value::UInt64(integer) => Ok(Value::Float(-(integer as f64))),
            Value::Float(number) => Ok(Value::Float(-number)),
            _ => Err(Diagnostic::new("unary '-' requires a number", line, column)),
        },
        other => Err(Diagnostic::new(
            format!("unsupported unary operator '{other}'"),
            line,
            column,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_division_is_float() {
        assert!(
            matches!(apply_binary("/", Value::Int(7), Value::Int(2), 1, 1), Ok(Value::Float(value)) if value == 3.5)
        );
    }

    #[test]
    fn floor_division_rounds_toward_negative_infinity() {
        assert!(matches!(
            apply_binary("/%", Value::Int(-7), Value::Int(3), 1, 1),
            Ok(Value::Int(-3))
        ));
        assert!(matches!(
            apply_binary("/%", Value::Int(7), Value::Int(3), 1, 1),
            Ok(Value::Int(2))
        ));
    }

    #[test]
    fn reference_equality_is_keyword_is() {
        assert!(matches!(
            apply_binary("is", Value::Int(1), Value::Float(1.0), 1, 1),
            Ok(Value::Bool(true))
        ));
        assert!(matches!(
            apply_binary("isnt", Value::Int(1), Value::Int(2), 1, 1),
            Ok(Value::Bool(true))
        ));
    }

    #[test]
    fn addition_concatenates_strings_and_numbers() {
        assert!(
            matches!(apply_binary("+", Value::Str("a".into()), Value::Int(1), 1, 1), Ok(Value::Str(text)) if text == "a1")
        );
    }

    #[test]
    fn integer_power_matches_cpp() {
        assert!(matches!(
            apply_binary("**", Value::Int(2), Value::Int(10), 1, 1),
            Ok(Value::Int(1024))
        ));
    }

    #[test]
    fn signed_integer_overflow_uses_wrapping_results() {
        assert!(matches!(
            apply_binary("+", Value::Int(i64::MAX), Value::Int(1), 1, 1),
            Ok(Value::Int(i64::MIN))
        ));
        assert!(matches!(
            apply_binary("-", Value::Int(i64::MIN), Value::Int(1), 1, 1),
            Ok(Value::Int(i64::MAX))
        ));
        assert!(matches!(
            apply_binary("*", Value::Int(i64::MAX), Value::Int(2), 1, 1),
            Ok(Value::Int(-2))
        ));
        assert!(matches!(
            apply_binary("**", Value::Int(2), Value::Int(63), 1, 1),
            Ok(Value::Int(i64::MIN))
        ));
        assert!(matches!(
            apply_binary("<<", Value::Int(1), Value::Int(63), 1, 1),
            Ok(Value::Int(i64::MIN))
        ));
        assert!(matches!(
            apply_binary("%", Value::Int(i64::MIN), Value::Int(-1), 1, 1),
            Ok(Value::Int(0))
        ));
        assert!(matches!(
            apply_binary("/%", Value::Int(i64::MIN), Value::Int(-1), 1, 1),
            Ok(Value::Int(i64::MIN))
        ));
        assert!(matches!(
            apply_unary("-", Value::Int(i64::MIN), 1, 1),
            Ok(Value::Int(i64::MIN))
        ));
    }
}
