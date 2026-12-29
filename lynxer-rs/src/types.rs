//! Type conversion at declaration, parameter, assignment and return
//! boundaries. Ported from `Environment::convertForType` in runtime.cpp so the
//! accepted values and error text match the C++ interpreter.

use crate::error::Diagnostic;
use crate::value::Value;
use std::collections::{HashMap, HashSet};
use std::cell::RefCell;

thread_local! {
    static TYPE_ALIASES: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

pub fn set_type_aliases(aliases: HashMap<String, String>) {
    TYPE_ALIASES.with(|cell| *cell.borrow_mut() = aliases);
}

pub fn clear_type_aliases() {
    TYPE_ALIASES.with(|cell| cell.borrow_mut().clear());
}

fn resolve_alias(name: &str) -> String {
    TYPE_ALIASES.with(|cell| {
        let map = cell.borrow();
        let mut current = name.to_string();
        let mut seen = HashSet::new();
        loop {
            if !seen.insert(current.clone()) { return current; }
            match map.get(&current) {
                Some(next) => current = next.clone(),
                None => return current,
            }
        }
    })
}

pub fn convert(value: Value, type_name: &str, line: i32, column: i32) -> Result<Value, Diagnostic> {
    let resolved = resolve_alias(type_name);
    let type_name = resolved.as_str();
    let mismatch = || {
        Diagnostic::new(
            format!("value cannot be assigned to type '{type_name}'"),
            line,
            column,
        )
    };

    match type_name {
        "any" => Ok(value),
        "none" => {
            if matches!(value, Value::None) {
                Ok(value)
            } else {
                Err(mismatch())
            }
        }
        "int" => match value {
            Value::Int(_) => Ok(value),
            Value::UInt64(number) => Err(Diagnostic::new(
                format!("value {number} is out of range for type 'int'"),
                line,
                column,
            )),
            Value::Float(number) if number.is_finite() && number.fract() == 0.0 => {
                let integer = number as i64;
                if integer as f64 == number {
                    Ok(Value::Int(integer))
                } else {
                    Err(Diagnostic::new(
                        format!(
                            "value {} is out of range for type 'int'",
                            crate::value::format_float(number)
                        ),
                        line,
                        column,
                    ))
                }
            }
            _ => Err(mismatch()),
        },
        "float" => match value {
            Value::Int(integer) => Ok(Value::Float(integer as f64)),
            Value::UInt64(integer) => Ok(Value::Float(integer as f64)),
            Value::Float(_) => Ok(value),
            _ => Err(mismatch()),
        },
        "num" => {
            if value.is_number() {
                Ok(value)
            } else {
                Err(mismatch())
            }
        }
        "numBool" | "bit" | "byte" | "uint8" | "uint16" | "uint32" | "uint64" | "int8"
        | "int16" | "int32" | "int64" => match &value {
            Value::Int(integer) => {
                if integer_in_range(type_name, *integer) {
                    Ok(value)
                } else {
                    Err(Diagnostic::new(
                        format!(
                            "value {} is out of range for type '{}'",
                            crate::value::value_to_string(&value),
                            type_name
                        ),
                        line,
                        column,
                    ))
                }
            }
            Value::UInt64(_) if type_name == "uint64" => Ok(value),
            Value::UInt64(integer) => Err(Diagnostic::new(
                format!("value {integer} is out of range for type '{type_name}'"),
                line,
                column,
            )),
            Value::Float(_) => Err(mismatch()),
            _ => Err(mismatch()),
        },
        "float32" | "float64" => match &value {
            Value::Int(_) => Ok(value),
            Value::UInt64(number) => Ok(Value::Float(*number as f64)),
            Value::Float(number) => {
                let limit = if type_name == "float32" {
                    3.4028234663852886e38
                } else {
                    1.7976931348623157e308
                };
                if number.is_finite() && number.abs() <= limit {
                    Ok(value)
                } else {
                    Err(Diagnostic::new(
                        format!(
                            "value {} is out of range for type '{}'",
                            crate::value::value_to_string(&value),
                            type_name
                        ),
                        line,
                        column,
                    ))
                }
            }
            _ => Err(mismatch()),
        },
        "functionAddress" => {
            if matches!(value, Value::Int(_) | Value::UInt64(_)) {
                Ok(value)
            } else {
                Err(mismatch())
            }
        }
        "function" => {
            if matches!(value, Value::Function(_)) {
                Ok(value)
            } else {
                Err(mismatch())
            }
        }
        "codeblock" => {
            if matches!(value, Value::Codeblock(_)) {
                Ok(value)
            } else {
                Err(mismatch())
            }
        }
        "str" => {
            if matches!(value, Value::Str(_)) {
                Ok(value)
            } else {
                Err(mismatch())
            }
        }
        "bool" => {
            if matches!(value, Value::Bool(_)) {
                Ok(value)
            } else {
                Err(mismatch())
            }
        }
        "char" => match value {
            Value::Char(_) => Ok(value),
            Value::Str(text) => {
                // The C++ build measures bytes, not code points: a multi-byte
                // UTF-8 character is not a char.
                if text.len() == 1 {
                    Ok(Value::Char(text))
                } else {
                    Err(Diagnostic::new(
                        format!("string length {} is not a char", text.len()),
                        line,
                        column,
                    ))
                }
            }
            _ => Err(mismatch()),
        },
        "list" => {
            if matches!(value, Value::List(_)) {
                Ok(value)
            } else {
                Err(mismatch())
            }
        }
        "tuple" => match value {
            Value::Tuple(_) => Ok(value),
            Value::List(items) => {
                eprintln!("Warning: line {line}, column {column} [LW005 deprecatedTupleCoercion]: tuple assigned from a bracketed list is deprecated; use the '(int 1, int 2)' form instead.");
                Ok(Value::Tuple(items))
            }
            _ => Err(mismatch()),
        },
        "vargroup" | "dict" => {
            if matches!(value, Value::Vargroup(_)) {
                Ok(value)
            } else {
                Err(mismatch())
            }
        }
        "bytes" => {
            if matches!(value, Value::Bytes(_)) {
                Ok(value)
            } else {
                Err(mismatch())
            }
        }
        "sentinel" => {
            if matches!(value, Value::Sentinel(_)) {
                Ok(value)
            } else {
                Err(mismatch())
            }
        }
        "object" => {
            if matches!(value, Value::Object(_)) {
                Ok(value)
            } else {
                Err(mismatch())
            }
        }
        name if matches!(&value, Value::Enum(enum_value) if enum_value.enum_name == name) => {
            Ok(value)
        }
        name if matches!(&value, Value::Struct(record) if record.type_name == name) => Ok(value),
        // sentinel, object, bytes, function, records and named
        // types are not represented by the port yet.
        _ => Err(mismatch()),
    }
}

fn integer_in_range(type_name: &str, value: i64) -> bool {
    match type_name {
        "numBool" | "bit" => (0..=1).contains(&value),
        "byte" | "uint8" => (0..=255).contains(&value),
        "uint16" => (0..=65535).contains(&value),
        "uint32" => (0..=4294967295).contains(&value),
        "uint64" => value >= 0,
        "int8" => (-128..=127).contains(&value),
        "int16" => (-32768..=32767).contains(&value),
        "int32" => (-2147483648..=2147483647).contains(&value),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn int_accepts_whole_floats_only() {
        assert!(matches!(
            convert(Value::Float(2.0), "int", 1, 1),
            Ok(Value::Int(2))
        ));
        assert!(convert(Value::Float(2.5), "int", 1, 1).is_err());
        assert!(convert(Value::Bool(true), "int", 1, 1).is_err());
    }

    #[test]
    fn fixed_width_ranges_are_enforced() {
        assert!(convert(Value::Int(200), "int8", 1, 1).is_err());
        assert!(convert(Value::Int(255), "byte", 1, 1).is_ok());
        assert!(convert(Value::Float(1.0), "int8", 1, 1).is_err());
    }

    #[test]
    fn char_accepts_one_character_strings() {
        assert!(matches!(
            convert(Value::Str("Z".into()), "char", 1, 1),
            Ok(Value::Char(text)) if text == "Z"
        ));
        assert!(convert(Value::Str("AB".into()), "char", 1, 1).is_err());
    }

    #[test]
    fn list_is_coerced_to_tuple_for_legacy_binding() {
        let list = Value::List(std::rc::Rc::new(vec![Value::Int(1)]));
        assert!(matches!(convert(list, "tuple", 1, 1), Ok(Value::Tuple(_))));
    }
}
