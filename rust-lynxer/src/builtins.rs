//! Core builtins ported from `lynxer/builtins.cpp`.
//!
//! `call` returns `Ok(None)` for names this module does not implement, so the
//! interpreter can fall through to its own builtins and report `unknown
//! function` exactly as the C++ interpreter does.

use std::rc::Rc;

use crate::error::Diagnostic;
use crate::value::{value_to_string, values_equal, SentinelValue, Value};

fn fail(message: impl Into<String>, line: i32, column: i32) -> Diagnostic {
    Diagnostic::new(message, line, column)
}

fn arity(
    args: &[Value],
    expected: usize,
    message: &str,
    line: i32,
    column: i32,
) -> Result<(), Diagnostic> {
    if args.len() != expected {
        Err(fail(message, line, column))
    } else {
        Ok(())
    }
}

fn as_str(value: &Value) -> Option<&str> {
    match value {
        Value::Str(text) | Value::Char(text) => Some(text),
        _ => None,
    }
}

fn as_list(value: &Value) -> Option<&Rc<Vec<Value>>> {
    if let Value::List(items) = value {
        Some(items)
    } else {
        None
    }
}

fn as_tuple(value: &Value) -> Option<&Rc<Vec<Value>>> {
    if let Value::Tuple(items) = value {
        Some(items)
    } else {
        None
    }
}

fn as_int(value: &Value, line: i32, column: i32) -> Result<i64, Diagnostic> {
    match value {
        Value::Int(number) => Ok(*number),
        Value::UInt64(number) if *number <= i64::MAX as u64 => Ok(*number as i64),
        Value::Bool(flag) => Ok(if *flag { 1 } else { 0 }),
        Value::Float(number) => Ok(*number as i64),
        _ => Err(fail("numeric value required", line, column)),
    }
}

fn resolve_index(
    index: i64,
    size: usize,
    who: &str,
    line: i32,
    column: i32,
) -> Result<usize, Diagnostic> {
    let count = size as i64;
    if index < -count || index >= count {
        return Err(fail(
            format!("{who} index {index} out of range for list of length {count}"),
            line,
            column,
        ));
    }
    Ok(if index >= 0 {
        index as usize
    } else {
        (index + count) as usize
    })
}

/// UTF-8 code points. Invalid bytes each count as one code point, matching
/// `utf8Count` in builtins.cpp.
fn char_indices(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut result = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        let lead = bytes[index];
        let length = if lead < 0x80 {
            1
        } else if (0xC2..=0xDF).contains(&lead) {
            2
        } else if (0xE0..=0xEF).contains(&lead) {
            3
        } else if (0xF0..=0xF4).contains(&lead) {
            4
        } else {
            1
        };
        let end = (index + length).min(bytes.len());
        if std::str::from_utf8(&bytes[index..end]).is_ok() {
            result.push((index, end));
            index = end;
        } else {
            result.push((index, index + 1));
            index += 1;
        }
    }
    result
}

fn list_of(items: Vec<Value>) -> Value {
    Value::List(Rc::new(items))
}

fn less(left: &Value, right: &Value) -> bool {
    if left.is_number() && right.is_number() {
        let a = match left {
            Value::Int(v) => *v as f64,
            Value::UInt64(v) => *v as f64,
            Value::Float(v) => *v,
            _ => unreachable!("is_number guards both numeric matches"),
        };
        let b = match right {
            Value::Int(v) => *v as f64,
            Value::UInt64(v) => *v as f64,
            Value::Float(v) => *v,
            _ => unreachable!("is_number guards both numeric matches"),
        };
        a < b
    } else if let (Some(a), Some(b)) = (as_str(left), as_str(right)) {
        a < b
    } else {
        value_to_string(left) < value_to_string(right)
    }
}

/// Dispatch one builtin. `None` means "not implemented here".
pub fn call(
    name: &str,
    args: &[Value],
    line: i32,
    column: i32,
) -> Result<Option<Value>, Diagnostic> {
    let value = match name {
        "returnType" => {
            arity(
                args,
                1,
                "returnType() takes exactly 1 argument",
                line,
                column,
            )?;
            Value::Str(args[0].type_name_owned())
        }
        "typeNameOf" => {
            arity(
                args,
                1,
                "typeNameOf() takes exactly 1 argument",
                line,
                column,
            )?;
            Value::Str(args[0].type_name_owned())
        }
        "sizeOf" => {
            arity(args, 1, "sizeOf() takes exactly 1 argument", line, column)?;
            Value::Int(match &args[0] {
                Value::Str(text) | Value::Char(text) => text.len() as i64,
                Value::List(items) | Value::Tuple(items) => items.len() as i64,
                Value::Bytes(bytes) => bytes.len() as i64,
                _ => 0,
            })
        }
        "sentinel" => {
            if args.len() > 1 || (!args.is_empty() && !matches!(args[0], Value::Str(_))) {
                return Err(fail(
                    "sentinel() expects zero or one string argument — sentinel(\"NAME\")",
                    line,
                    column,
                ));
            }
            let name = args.first().map_or_else(String::new, |value| {
                if let Value::Str(name) = value {
                    name.clone()
                } else {
                    String::new()
                }
            });
            Value::Sentinel(Rc::new(SentinelValue { name }))
        }
        "object" => {
            arity(args, 0, "object() takes no arguments", line, column)?;
            Value::Object(Rc::new(()))
        }
        "bytesOf" => {
            arity(args, 1, "bytesOf() takes exactly 1 argument", line, column)?;
            let Value::Str(text) = &args[0] else {
                return Err(fail("bytesOf() expects a str", line, column));
            };
            Value::Bytes(Rc::new(text.as_bytes().to_vec()))
        }
        "bytesToStr" => {
            arity(
                args,
                1,
                "bytesToStr() takes exactly 1 argument",
                line,
                column,
            )?;
            let Value::Bytes(bytes) = &args[0] else {
                return Err(fail("bytesToStr() expects a bytes value", line, column));
            };
            let text = String::from_utf8(bytes.as_ref().clone())
                .map_err(|_| fail("bytesToStr() contains invalid UTF-8", line, column))?;
            Value::Str(text)
        }
        "bytesLength" => {
            arity(
                args,
                1,
                "bytesLength() takes exactly 1 argument",
                line,
                column,
            )?;
            let Value::Bytes(bytes) = &args[0] else {
                return Err(fail("bytesLength() expects a bytes value", line, column));
            };
            Value::Int(bytes.len() as i64)
        }
        "bytesAt" => {
            arity(args, 2, "bytesAt() takes exactly 2 arguments", line, column)?;
            let Value::Bytes(bytes) = &args[0] else {
                return Err(fail("bytesAt() expects a bytes value", line, column));
            };
            let index = as_int(&args[1], line, column)?;
            Value::Int(if index < 0 {
                -1
            } else {
                bytes.get(index as usize).copied().map_or(-1, i64::from)
            })
        }
        "bytesToHex" => {
            arity(
                args,
                1,
                "bytesToHex() takes exactly 1 argument",
                line,
                column,
            )?;
            let Value::Bytes(bytes) = &args[0] else {
                return Err(fail("bytesToHex() expects a bytes value", line, column));
            };
            let mut hex = String::with_capacity(bytes.len() * 2);
            for byte in bytes.iter() {
                use std::fmt::Write;
                write!(&mut hex, "{byte:02x}").expect("writing to a string cannot fail");
            }
            Value::Str(hex)
        }
        "bytesFromHex" => {
            arity(
                args,
                1,
                "bytesFromHex() takes exactly 1 argument",
                line,
                column,
            )?;
            let Some(text) = args.first().and_then(|value| match value {
                Value::Str(text) => Some(text.as_str()),
                _ => None,
            }) else {
                return Err(fail("bytesFromHex() expects a str", line, column));
            };
            if text.len() % 2 != 0 {
                return Err(fail(
                    "bytesFromHex() expects an even number of hex digits",
                    line,
                    column,
                ));
            }
            let mut bytes = Vec::with_capacity(text.len() / 2);
            for pair in text.as_bytes().chunks(2) {
                let digit = |byte: u8| match byte {
                    b'0'..=b'9' => Some(byte - b'0'),
                    b'a'..=b'f' => Some(byte - b'a' + 10),
                    b'A'..=b'F' => Some(byte - b'A' + 10),
                    _ => None,
                };
                let (Some(high), Some(low)) = (digit(pair[0]), digit(pair[1])) else {
                    return Err(fail(
                        "bytesFromHex() found a non-hex character",
                        line,
                        column,
                    ));
                };
                bytes.push((high << 4) | low);
            }
            Value::Bytes(Rc::new(bytes))
        }
        "listToBytes" => {
            arity(
                args,
                1,
                "listToBytes() takes exactly 1 argument",
                line,
                column,
            )?;
            let Some(items) = as_list(&args[0]) else {
                return Err(fail("listToBytes() expects a list", line, column));
            };
            let mut bytes = Vec::with_capacity(items.len() * 8);
            for item in items.iter() {
                if !item.is_number() {
                    return Err(fail(
                        "listToBytes() expects a list of numbers",
                        line,
                        column,
                    ));
                }
                bytes.extend_from_slice(&item.as_number(line, column)?.to_le_bytes());
            }
            Value::Bytes(Rc::new(bytes))
        }
        "bytesToList" => {
            arity(
                args,
                1,
                "bytesToList() takes exactly 1 argument",
                line,
                column,
            )?;
            let Value::Bytes(bytes) = &args[0] else {
                return Err(fail("bytesToList() expects a bytes value", line, column));
            };
            if bytes.len() % 8 != 0 {
                return Err(fail(
                    "bytesToList() expects a multiple of 8 bytes",
                    line,
                    column,
                ));
            }
            let values = bytes
                .chunks(8)
                .map(|chunk| {
                    Value::Float(f64::from_le_bytes(chunk.try_into().expect("8-byte chunk")))
                })
                .collect();
            list_of(values)
        }
        "charAt" => {
            if args.len() != 2 || as_str(&args[0]).is_none() || !matches!(args[1], Value::Int(_)) {
                return Err(fail(
                    "charAt(str, int) expects a string and an index",
                    line,
                    column,
                ));
            }
            let text = as_str(&args[0]).unwrap();
            let index = as_int(&args[1], line, column)?;
            let chars = char_indices(text);
            if index < 0 || index as usize >= chars.len() {
                return Err(fail("charAt() index is out of range", line, column));
            }
            let (start, end) = chars[index as usize];
            Value::Str(text[start..end].to_string())
        }
        "charCode" => {
            arity(args, 1, "charCode() takes exactly 1 argument", line, column)?;
            let Some(text) = as_str(&args[0]) else {
                return Err(fail("charCode() expects a char or a string", line, column));
            };
            if text.is_empty() {
                Value::Int(-1)
            } else {
                Value::Int(text.chars().next().unwrap() as i64)
            }
        }
        "charOf" => {
            arity(args, 1, "charOf() takes exactly 1 argument", line, column)?;
            let Value::Int(code) = args[0] else {
                return Err(fail("charOf() expects an int code", line, column));
            };
            if !(0..=0x10FFFF).contains(&code) || (0xD800..=0xDFFF).contains(&code) {
                return Err(fail(
                    "charOf() code must be a Unicode code point (0..0x10FFFF, excluding the surrogate range)",
                    line, column,
                ));
            }
            Value::Char(char::from_u32(code as u32).unwrap().to_string())
        }
        "substring" => {
            if args.len() != 3
                || as_str(&args[0]).is_none()
                || !matches!(args[1], Value::Int(_))
                || !matches!(args[2], Value::Int(_))
            {
                return Err(fail(
                    "substring(str, start, end) expects a string and two indexes",
                    line,
                    column,
                ));
            }
            let text = as_str(&args[0]).unwrap();
            let start = as_int(&args[1], line, column)?;
            let end = as_int(&args[2], line, column)?;
            let chars = char_indices(text);
            if start < 0 || end < start || end as usize > chars.len() {
                return Err(fail("substring() range is out of bounds", line, column));
            }
            let first = chars[start as usize].0;
            let last = if end as usize == chars.len() {
                text.len()
            } else {
                chars[end as usize].0
            };
            Value::Str(text[first..last].to_string())
        }
        "trim" => {
            arity(args, 1, "trim() takes exactly 1 argument", line, column)?;
            let Some(text) = as_str(&args[0]) else {
                return Err(fail("trim() expects a string", line, column));
            };
            Value::Str(text.trim().to_string())
        }
        "upper" => {
            arity(args, 1, "upper() takes exactly 1 argument", line, column)?;
            let Some(text) = as_str(&args[0]) else {
                return Err(fail("upper() expects a string", line, column));
            };
            Value::Str(text.to_uppercase())
        }
        "lower" => {
            arity(args, 1, "lower() takes exactly 1 argument", line, column)?;
            let Some(text) = as_str(&args[0]) else {
                return Err(fail("lower() expects a string", line, column));
            };
            Value::Str(text.to_lowercase())
        }
        "replace" => {
            arity(args, 3, "replace() takes exactly 3 arguments", line, column)?;
            let (Some(text), Some(old), Some(new)) =
                (as_str(&args[0]), as_str(&args[1]), as_str(&args[2]))
            else {
                return Err(fail("replace() expects three strings", line, column));
            };
            if old.is_empty() {
                Value::Str(text.to_string())
            } else {
                Value::Str(text.replace(old, new))
            }
        }
        "splitStr" => {
            if args.len() != 2 || as_str(&args[0]).is_none() || as_str(&args[1]).is_none() {
                return Err(fail(
                    "splitStr(str, sep) expects two string arguments",
                    line,
                    column,
                ));
            }
            let text = as_str(&args[0]).unwrap();
            let separator = as_str(&args[1]).unwrap();
            if separator.is_empty() {
                return Err(fail("splitStr() separator cannot be empty", line, column));
            }
            list_of(
                text.split(separator)
                    .map(|part| Value::Str(part.to_string()))
                    .collect(),
            )
        }
        "range" | "seqFromTo" => {
            let usage = if name == "range" {
                "range() expects 1, 2, or 3 integer arguments: range(stop), range(start, stop), or range(start, stop, step)"
            } else {
                "seqFromTo() expects exactly 3 numeric arguments — seqFromTo(start, stop, step)"
            };
            if name == "range" && (args.is_empty() || args.len() > 3)
                || name == "seqFromTo" && args.len() != 3
            {
                return Err(fail(usage, line, column));
            }
            for argument in args {
                if !argument.is_number() {
                    return Err(fail(usage, line, column));
                }
            }
            let (start, stop, step) = match args.len() {
                1 => (0, as_int(&args[0], line, column)?, 1),
                2 => (
                    as_int(&args[0], line, column)?,
                    as_int(&args[1], line, column)?,
                    1,
                ),
                _ => (
                    as_int(&args[0], line, column)?,
                    as_int(&args[1], line, column)?,
                    as_int(&args[2], line, column)?,
                ),
            };
            if step == 0 {
                return Err(fail(
                    if name == "range" {
                        "range() step cannot be 0"
                    } else {
                        "seqFromTo() step cannot be 0"
                    },
                    line,
                    column,
                ));
            }
            let mut values = Vec::new();
            let mut current = start;
            while if step > 0 {
                current < stop
            } else {
                current > stop
            } {
                values.push(Value::Int(current));
                current = current.wrapping_add(step);
            }
            list_of(values)
        }
        "listPush" | "listExtend" | "listContains" | "contains" | "listGet" | "listSet"
        | "listSlice" | "listJoin" | "listIndex" | "listRemove" | "listRepeat" | "sortList"
        | "reverseList" | "listFirst" | "listLast" | "listHead" | "listTail" | "listCount"
        | "listInsert" | "listClear" | "listAvg" | "listZip" | "anyOf" | "allOf" | "sumOf"
        | "listMin" | "listMax" | "listPop" | "listFlatten" | "listUnique" => {
            call_list(name, args, line, column)?
        }
        "tupleCreate" | "tupleGet" | "tupleLen" | "tupleContains" | "tupleIndex" | "tupleSlice"
        | "tupleToList" | "listToTuple" | "tupleConcat" | "tupleCount" | "tupleFirst"
        | "tupleLast" | "tupleReverse" | "tupleMin" | "tupleMax" | "tupleSum" | "tupleAny"
        | "tupleAll" | "tupleUnique" | "tupleZip" | "tupleJoin" => {
            call_tuple(name, args, line, column)?
        }
        "sleep" | "foreverDelay" => {
            arity(
                args,
                1,
                "sleep(seconds) expects exactly one number",
                line,
                column,
            )?;
            let Some(seconds) = numeric(&args[0]) else {
                return Err(fail(
                    "sleep(seconds) expects exactly one number",
                    line,
                    column,
                ));
            };
            if seconds < 0.0 {
                return Err(fail("sleep() duration cannot be negative", line, column));
            }
            std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
            Value::None
        }
        "suppressForeverWarning" | "suppressDeprecationWarning" => Value::None,
        _ => return Ok(None),
    };
    Ok(Some(value))
}

fn numeric(value: &Value) -> Option<f64> {
    match value {
        Value::Int(number) => Some(*number as f64),
        Value::UInt64(number) => Some(*number as f64),
        Value::Float(number) => Some(*number),
        _ => None,
    }
}

fn call_list(name: &str, args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let value = match name {
        "listPush" => {
            if args.len() != 2 || as_list(&args[0]).is_none() {
                return Err(fail(
                    "listPush(list, item) expects a list and a value",
                    line,
                    column,
                ));
            }
            let mut items = (**as_list(&args[0]).unwrap()).clone();
            items.push(args[1].clone());
            list_of(items)
        }
        "listPop" => {
            if args.len() != 1 || as_list(&args[0]).is_none() {
                return Err(fail("listPop(list) expects a list", line, column));
            }
            let items = as_list(&args[0]).unwrap();
            if items.is_empty() {
                return Err(fail("listPop() called on an empty list", line, column));
            }
            items.last().unwrap().clone()
        }
        "listGet" | "tupleGet" => {
            if args.len() != 2 || as_list(&args[0]).is_none() || numeric(&args[1]).is_none() {
                return Err(fail(
                    "listGet(list, idx) expects a list and an integer index",
                    line,
                    column,
                ));
            }
            let items = as_list(&args[0]).unwrap();
            let index = resolve_index(
                as_int(&args[1], line, column)?,
                items.len(),
                "listGet()",
                line,
                column,
            )?;
            items[index].clone()
        }
        "listSet" => {
            if args.len() != 3 || as_list(&args[0]).is_none() || numeric(&args[1]).is_none() {
                return Err(fail(
                    "listSet(list, idx, val) expects a list, an integer index, and a value",
                    line,
                    column,
                ));
            }
            let mut items = (**as_list(&args[0]).unwrap()).clone();
            let index = resolve_index(
                as_int(&args[1], line, column)?,
                items.len(),
                "listSet()",
                line,
                column,
            )?;
            items[index] = args[2].clone();
            list_of(items)
        }
        "listSlice" | "tupleSlice" => {
            if args.len() != 3
                || as_list(&args[0]).is_none()
                || numeric(&args[1]).is_none()
                || numeric(&args[2]).is_none()
            {
                return Err(fail(
                    "listSlice(list, start, stop) expects a list and two integer indices",
                    line,
                    column,
                ));
            }
            let items = as_list(&args[0]).unwrap();
            let count = items.len() as i64;
            let normalize = |index: i64| -> i64 {
                if index < 0 {
                    (count + index).max(0)
                } else {
                    index.min(count)
                }
            };
            let start = normalize(as_int(&args[1], line, column)?) as usize;
            let stop = normalize(as_int(&args[2], line, column)?) as usize;
            list_of(items[start..stop.max(start)].to_vec())
        }
        "listContains" | "contains" | "listIndex" => {
            let usage = if name == "listIndex" {
                "listIndex(list, item) expects a list and a value"
            } else {
                "listContains(list, item) expects a list and a value"
            };
            if args.len() != 2 || as_list(&args[0]).is_none() {
                return Err(fail(usage, line, column));
            }
            let items = as_list(&args[0]).unwrap();
            if name == "listIndex" {
                let target = value_to_string(&args[1]);
                Value::Int(
                    items
                        .iter()
                        .position(|item| value_to_string(item) == target)
                        .map(|index| index as i64)
                        .unwrap_or(-1),
                )
            } else {
                Value::Bool(items.iter().any(|item| values_equal(item, &args[1])))
            }
        }
        "listJoin" => {
            if args.len() != 2 || as_list(&args[0]).is_none() || as_str(&args[1]).is_none() {
                return Err(fail(
                    "listJoin(list, sep) expects a list and a string separator",
                    line,
                    column,
                ));
            }
            let separator = as_str(&args[1]).unwrap();
            let items = as_list(&args[0]).unwrap();
            let parts: Vec<String> = items.iter().map(value_to_string).collect();
            Value::Str(parts.join(separator))
        }
        "listRemove" => {
            if args.len() != 2 || as_list(&args[0]).is_none() || numeric(&args[1]).is_none() {
                return Err(fail(
                    "listRemove(list, idx) expects a list and an integer index",
                    line,
                    column,
                ));
            }
            let mut items = (**as_list(&args[0]).unwrap()).clone();
            let index = resolve_index(
                as_int(&args[1], line, column)?,
                items.len(),
                "listRemove()",
                line,
                column,
            )?;
            items.remove(index);
            list_of(items)
        }
        "listRepeat" => {
            if args.len() != 2 || numeric(&args[1]).is_none() {
                return Err(fail(
                    "listRepeat(value, count) expects a value and integer count",
                    line,
                    column,
                ));
            }
            let count = as_int(&args[1], line, column)?;
            if count < 0 {
                return Err(fail("listRepeat() count cannot be negative", line, column));
            }
            list_of(vec![args[0].clone(); count as usize])
        }
        "sortList" | "reverseList" | "listFirst" | "listLast" | "listAvg" | "sumOf" | "listMin"
        | "listMax" | "listClear" | "anyOf" | "allOf" => {
            let usage = match name {
                "sortList" => "sortList(list) or sortList(list, reverse) expects a list",
                "reverseList" => "reverseList(list) expects a list",
                "listFirst" => "listFirst(list) expects a list",
                "listLast" => "listLast(list) expects a list",
                "listAvg" => "listAvg(list) expects a list",
                "sumOf" => "sumOf(list) expects a list",
                "listMin" => "listMin(list) expects a list",
                "listMax" => "listMax(list) expects a list",
                "listClear" => "listClear(list) expects a list",
                "anyOf" => "anyOf(list) expects a list",
                _ => "allOf(list) expects a list",
            };
            if args.is_empty() || as_list(&args[0]).is_none() {
                return Err(fail(usage, line, column));
            }
            let mut items = (**as_list(&args[0]).unwrap()).clone();
            match name {
                "sortList" => {
                    let mut reverse = false;
                    if args.len() == 2 {
                        let Value::Bool(flag) = args[1] else {
                            return Err(fail(usage, line, column));
                        };
                        reverse = flag;
                    }
                    items.sort_by(|a, b| {
                        let ordering = if less(a, b) {
                            std::cmp::Ordering::Less
                        } else if less(b, a) {
                            std::cmp::Ordering::Greater
                        } else {
                            std::cmp::Ordering::Equal
                        };
                        if reverse {
                            ordering.reverse()
                        } else {
                            ordering
                        }
                    });
                    list_of(items)
                }
                "reverseList" => {
                    items.reverse();
                    list_of(items)
                }
                "listFirst" => items.first().cloned().unwrap_or(Value::None),
                "listLast" => items.last().cloned().unwrap_or(Value::None),
                "listClear" => list_of(Vec::new()),
                "listAvg" => {
                    let numbers: Vec<f64> = items.iter().filter_map(numeric).collect();
                    if numbers.is_empty() {
                        Value::Float(0.0)
                    } else {
                        Value::Float(numbers.iter().sum::<f64>() / numbers.len() as f64)
                    }
                }
                "sumOf" => {
                    let any_float = items.iter().any(|item| matches!(item, Value::Float(_)));
                    if any_float {
                        Value::Float(items.iter().filter_map(numeric).sum())
                    } else {
                        Value::Int(
                            items
                                .iter()
                                .filter_map(|item| match item {
                                    Value::Int(value) => Some(*value),
                                    _ => None,
                                })
                                .sum(),
                        )
                    }
                }
                "listMin" | "listMax" => {
                    if items.is_empty() {
                        return Err(fail(
                            if name == "listMin" {
                                "min() arg is an empty sequence"
                            } else {
                                "max() arg is an empty sequence"
                            },
                            line,
                            column,
                        ));
                    }
                    let picked = if name == "listMin" {
                        items.iter().min_by(|a, b| {
                            if less(a, b) {
                                std::cmp::Ordering::Less
                            } else if less(b, a) {
                                std::cmp::Ordering::Greater
                            } else {
                                std::cmp::Ordering::Equal
                            }
                        })
                    } else {
                        items.iter().max_by(|a, b| {
                            if less(a, b) {
                                std::cmp::Ordering::Less
                            } else if less(b, a) {
                                std::cmp::Ordering::Greater
                            } else {
                                std::cmp::Ordering::Equal
                            }
                        })
                    };
                    picked.unwrap().clone()
                }
                "anyOf" => Value::Bool(items.iter().any(|item| item.is_truthy())),
                _ => Value::Bool(items.iter().all(|item| item.is_truthy())),
            }
        }
        "listHead" | "listTail" => {
            if args.len() != 2 || as_list(&args[0]).is_none() || numeric(&args[1]).is_none() {
                return Err(fail(
                    if name == "listHead" {
                        "listHead(list, count) expects a list and an integer count"
                    } else {
                        "listTail(list, count) expects a list and an integer count"
                    },
                    line,
                    column,
                ));
            }
            let count = as_int(&args[1], line, column)?;
            if count < 0 {
                return Err(fail(
                    if name == "listHead" {
                        "listHead() count cannot be negative"
                    } else {
                        "listTail() count cannot be negative"
                    },
                    line,
                    column,
                ));
            }
            let items = as_list(&args[0]).unwrap();
            let take = (count as usize).min(items.len());
            if name == "listHead" {
                list_of(items[..take].to_vec())
            } else {
                list_of(items[items.len() - take..].to_vec())
            }
        }
        "listCount" => {
            if args.len() != 2 || as_list(&args[0]).is_none() {
                return Err(fail(
                    "listCount(list, value) expects a list and a value",
                    line,
                    column,
                ));
            }
            let target = value_to_string(&args[1]);
            Value::Int(
                as_list(&args[0])
                    .unwrap()
                    .iter()
                    .filter(|item| value_to_string(item) == target)
                    .count() as i64,
            )
        }
        "listExtend" => {
            if args.len() != 2 || as_list(&args[0]).is_none() || as_list(&args[1]).is_none() {
                return Err(fail(
                    "listExtend(list1, list2) expects two lists",
                    line,
                    column,
                ));
            }
            let mut items = (**as_list(&args[0]).unwrap()).clone();
            items.extend(as_list(&args[1]).unwrap().iter().cloned());
            list_of(items)
        }
        "listInsert" => {
            if args.len() != 3 || as_list(&args[0]).is_none() || numeric(&args[1]).is_none() {
                return Err(fail(
                    "listInsert(list, index, value) expects a list, integer index, and value",
                    line,
                    column,
                ));
            }
            let mut items = (**as_list(&args[0]).unwrap()).clone();
            let count = items.len() as i64;
            let mut index = as_int(&args[1], line, column)?;
            if index < 0 {
                index = (count + index).max(0);
            }
            index = index.min(count);
            items.insert(index as usize, args[2].clone());
            list_of(items)
        }
        "listZip" => {
            if args.len() != 2 || as_list(&args[0]).is_none() || as_list(&args[1]).is_none() {
                return Err(fail(
                    "listZip(list1, list2) expects two lists",
                    line,
                    column,
                ));
            }
            let left = as_list(&args[0]).unwrap();
            let right = as_list(&args[1]).unwrap();
            list_of(
                left.iter()
                    .zip(right.iter())
                    .map(|(a, b)| Value::Tuple(Rc::new(vec![a.clone(), b.clone()])))
                    .collect(),
            )
        }
        "listFlatten" => {
            if args.len() != 1 || as_list(&args[0]).is_none() {
                return Err(fail("listFlatten(list) expects a list", line, column));
            }
            let mut items = Vec::new();
            for item in as_list(&args[0]).unwrap().iter() {
                if let Value::List(nested) = item {
                    items.extend(nested.iter().cloned());
                } else {
                    items.push(item.clone());
                }
            }
            list_of(items)
        }
        "listUnique" => {
            if args.len() != 1 || as_list(&args[0]).is_none() {
                return Err(fail("listUnique(list) expects a list", line, column));
            }
            let mut items: Vec<Value> = Vec::new();
            for item in as_list(&args[0]).unwrap().iter() {
                if !items.iter().any(|existing| values_equal(existing, item)) {
                    items.push(item.clone());
                }
            }
            list_of(items)
        }
        _ => return Err(fail(format!("unknown function '{name}'"), line, column)),
    };
    Ok(value)
}

fn call_tuple(name: &str, args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let value = match name {
        "tupleCreate" => Value::Tuple(Rc::new(args.to_vec())),
        "tupleGet" => {
            if args.len() != 2 || as_tuple(&args[0]).is_none() || numeric(&args[1]).is_none() {
                return Err(fail(
                    "tupleGet(tuple, idx) expects a tuple and an integer index",
                    line,
                    column,
                ));
            }
            let items = as_tuple(&args[0]).unwrap();
            let index = resolve_index(
                as_int(&args[1], line, column)?,
                items.len(),
                "tupleGet()",
                line,
                column,
            )?;
            items[index].clone()
        }
        "tupleLen" => {
            if args.len() != 1 || as_tuple(&args[0]).is_none() {
                return Err(fail("tupleLen(tuple) expects a tuple", line, column));
            }
            Value::Int(as_tuple(&args[0]).unwrap().len() as i64)
        }
        "tupleToList" => {
            if args.len() != 1 || as_tuple(&args[0]).is_none() {
                return Err(fail("tupleToList(tuple) expects a tuple", line, column));
            }
            list_of((**as_tuple(&args[0]).unwrap()).clone())
        }
        "listToTuple" => {
            if args.len() != 1 || as_list(&args[0]).is_none() {
                return Err(fail("listToTuple(list) expects a list", line, column));
            }
            Value::Tuple(Rc::new((**as_list(&args[0]).unwrap()).clone()))
        }
        "tupleConcat" => {
            if args.len() != 2 || as_tuple(&args[0]).is_none() || as_tuple(&args[1]).is_none() {
                return Err(fail(
                    "tupleConcat(tuple1, tuple2) expects two tuples",
                    line,
                    column,
                ));
            }
            let mut items = (**as_tuple(&args[0]).unwrap()).clone();
            items.extend(as_tuple(&args[1]).unwrap().iter().cloned());
            Value::Tuple(Rc::new(items))
        }
        "tupleContains" => {
            if args.len() != 2 || as_tuple(&args[0]).is_none() {
                return Err(fail(
                    "tupleContains(tuple, item) expects a tuple and a value",
                    line,
                    column,
                ));
            }
            Value::Bool(
                as_tuple(&args[0])
                    .unwrap()
                    .iter()
                    .any(|item| values_equal(item, &args[1])),
            )
        }
        "tupleIndex" => {
            if args.len() != 2 || as_tuple(&args[0]).is_none() {
                return Err(fail(
                    "tupleIndex(tuple, item) expects a tuple and a value",
                    line,
                    column,
                ));
            }
            let target = value_to_string(&args[1]);
            Value::Int(
                as_tuple(&args[0])
                    .unwrap()
                    .iter()
                    .position(|item| value_to_string(item) == target)
                    .map(|index| index as i64)
                    .unwrap_or(-1),
            )
        }
        "tupleCount" => {
            if args.len() != 2 || as_tuple(&args[0]).is_none() {
                return Err(fail(
                    "tupleCount(tuple, value) expects a tuple and a value",
                    line,
                    column,
                ));
            }
            let target = value_to_string(&args[1]);
            Value::Int(
                as_tuple(&args[0])
                    .unwrap()
                    .iter()
                    .filter(|item| value_to_string(item) == target)
                    .count() as i64,
            )
        }
        "tupleFirst" | "tupleLast" => {
            let usage = if name == "tupleFirst" {
                "tupleFirst(tuple) expects a tuple"
            } else {
                "tupleLast(tuple) expects a tuple"
            };
            if args.len() != 1 || as_tuple(&args[0]).is_none() {
                return Err(fail(usage, line, column));
            }
            let items = as_tuple(&args[0]).unwrap();
            if name == "tupleFirst" {
                items.first().cloned().unwrap_or(Value::None)
            } else {
                items.last().cloned().unwrap_or(Value::None)
            }
        }
        "tupleReverse" => {
            if args.len() != 1 || as_tuple(&args[0]).is_none() {
                return Err(fail("tupleReverse(tuple) expects a tuple", line, column));
            }
            let mut items = (**as_tuple(&args[0]).unwrap()).clone();
            items.reverse();
            Value::Tuple(Rc::new(items))
        }
        "tupleSum" | "tupleMin" | "tupleMax" | "tupleAny" | "tupleAll" => {
            let usage = format!("{name}(tuple) expects a tuple");
            if args.len() != 1 || as_tuple(&args[0]).is_none() {
                return Err(fail(usage, line, column));
            }
            let items = as_tuple(&args[0]).unwrap();
            match name {
                "tupleSum" => {
                    if items.iter().any(|item| matches!(item, Value::Float(_))) {
                        Value::Float(items.iter().filter_map(numeric).sum())
                    } else {
                        Value::Int(
                            items
                                .iter()
                                .filter_map(|item| {
                                    if let Value::Int(v) = item {
                                        Some(*v)
                                    } else {
                                        None
                                    }
                                })
                                .sum(),
                        )
                    }
                }
                "tupleMin" | "tupleMax" => {
                    if items.is_empty() {
                        return Err(fail("min() arg is an empty sequence", line, column));
                    }
                    let picked = if name == "tupleMin" {
                        items.iter().min_by(|a, b| {
                            if less(a, b) {
                                std::cmp::Ordering::Less
                            } else if less(b, a) {
                                std::cmp::Ordering::Greater
                            } else {
                                std::cmp::Ordering::Equal
                            }
                        })
                    } else {
                        items.iter().max_by(|a, b| {
                            if less(a, b) {
                                std::cmp::Ordering::Less
                            } else if less(b, a) {
                                std::cmp::Ordering::Greater
                            } else {
                                std::cmp::Ordering::Equal
                            }
                        })
                    };
                    picked.unwrap().clone()
                }
                "tupleAny" => Value::Bool(items.iter().any(|item| item.is_truthy())),
                _ => Value::Bool(items.iter().all(|item| item.is_truthy())),
            }
        }
        "tupleUnique" => {
            if args.len() != 1 || as_tuple(&args[0]).is_none() {
                return Err(fail("tupleUnique(tuple) expects a tuple", line, column));
            }
            let mut items: Vec<Value> = Vec::new();
            for item in as_tuple(&args[0]).unwrap().iter() {
                if !items.iter().any(|existing| values_equal(existing, item)) {
                    items.push(item.clone());
                }
            }
            Value::Tuple(Rc::new(items))
        }
        "tupleZip" => {
            if args.len() != 2 || as_tuple(&args[0]).is_none() || as_tuple(&args[1]).is_none() {
                return Err(fail(
                    "tupleZip(tuple1, tuple2) expects two tuples",
                    line,
                    column,
                ));
            }
            Value::Tuple(Rc::new(
                as_tuple(&args[0])
                    .unwrap()
                    .iter()
                    .zip(as_tuple(&args[1]).unwrap().iter())
                    .map(|(a, b)| Value::Tuple(Rc::new(vec![a.clone(), b.clone()])))
                    .collect(),
            ))
        }
        "tupleJoin" => {
            if args.len() != 2 || as_tuple(&args[0]).is_none() || as_str(&args[1]).is_none() {
                return Err(fail(
                    "tupleJoin(tuple, sep) expects a tuple and a string separator",
                    line,
                    column,
                ));
            }
            let parts: Vec<String> = as_tuple(&args[0])
                .unwrap()
                .iter()
                .map(value_to_string)
                .collect();
            Value::Str(parts.join(as_str(&args[1]).unwrap()))
        }
        "tupleSlice" => {
            return call_list("listSlice", args, line, column).map(|value| match value {
                Value::List(items) => Value::Tuple(items),
                other => other,
            })
        }
        _ => return Ok(Value::None),
    };
    Ok(value)
}
