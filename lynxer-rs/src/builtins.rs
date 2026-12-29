//! Core builtins ported from `lynxer/builtins.cpp`.
//!
//! `call` returns `Ok(None)` for names this module does not implement, so the
//! interpreter can fall through to its own builtins and report `unknown
//! function` exactly as the C++ interpreter does.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

use crate::error::Diagnostic;
use crate::value::{value_to_string, SentinelValue, Value};

thread_local! {
    /// Paths materialized for `--include` assets. Empty until `--compile` /
    /// embedding wires `set_bundled_assets`.
    static BUNDLED_ASSETS: RefCell<BTreeMap<String, String>> = const { RefCell::new(BTreeMap::new()) };
}

/// Replace the bundled-asset table used by `bundledFile` / `bundledFiles`.
pub fn set_bundled_assets(assets: BTreeMap<String, String>) {
    BUNDLED_ASSETS.with(|slot| *slot.borrow_mut() = assets);
}

fn bundled_asset_path(name: &str) -> String {
    BUNDLED_ASSETS.with(|slot| slot.borrow().get(name).cloned().unwrap_or_default())
}

fn bundled_asset_names() -> Vec<String> {
    BUNDLED_ASSETS.with(|slot| {
        slot.borrow()
            .iter()
            .filter(|(key, _)| {
                Path::new(key.as_str())
                    .file_name()
                    .and_then(|value| value.to_str())
                    == Some(key.as_str())
            })
            .map(|(key, _)| key.clone())
            .collect()
    })
}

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

fn json_string(text: &str) -> String {
    let mut output = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            character if character <= '\u{1f}' => {
                use std::fmt::Write;
                write!(&mut output, "\\u{:04x}", character as u32)
                    .expect("writing to a string cannot fail");
            }
            character => output.push(character),
        }
    }
    output.push('"');
    output
}

fn json_value(value: &Value) -> String {
    match value {
        Value::None => "null".to_string(),
        Value::Int(number) => number.to_string(),
        Value::Float(number) if number.is_finite() => {
            let mut rendered = crate::value::format_float(*number);
            if !rendered.contains('.') && !rendered.contains('e') {
                rendered.push_str(".0");
            }
            rendered
        }
        Value::Float(_) => "null".to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Str(text) => json_string(text),
        Value::List(items) | Value::Tuple(items) => format!(
            "[{}]",
            items.iter().map(json_value).collect::<Vec<_>>().join(", ")
        ),
        _ => json_string(&value_to_string(value)),
    }
}

fn json_key(value: &Value) -> String {
    match value {
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::None => "None".to_string(),
        _ => value_to_string(value),
    }
}

fn sort_category(value: &Value) -> u8 {
    if value.is_number() {
        0
    } else if matches!(value, Value::Str(_)) {
        1
    } else {
        2
    }
}

fn sort_less(left: &Value, right: &Value, line: i32, column: i32) -> Result<bool, Diagnostic> {
    let left_category = sort_category(left);
    let right_category = sort_category(right);
    if left_category != right_category {
        return Err(fail(
            format!(
                "sortList() failed: '<' not supported between values of type '{}' and '{}'",
                left.type_name_owned(),
                right.type_name_owned()
            ),
            line,
            column,
        ));
    }
    if left_category == 0 {
        Ok(left.as_number(line, column)? < right.as_number(line, column)?)
    } else {
        Ok(value_to_string(left) < value_to_string(right))
    }
}

fn sort_values(
    items: &mut [Value],
    descending: bool,
    line: i32,
    column: i32,
) -> Result<(), Diagnostic> {
    let Some(first) = items.first() else {
        return Ok(());
    };
    let category = sort_category(first);
    for item in &items[1..] {
        if sort_category(item) != category {
            sort_less(first, item, line, column)?;
        }
    }
    items.sort_by(|left, right| {
        let ordering = if category == 0 {
            numeric(left)
                .expect("numeric sort category")
                .partial_cmp(&numeric(right).expect("numeric sort category"))
                .unwrap_or(std::cmp::Ordering::Equal)
        } else {
            value_to_string(left).cmp(&value_to_string(right))
        };
        if descending {
            ordering.reverse()
        } else {
            ordering
        }
    });
    Ok(())
}

fn extreme_of(
    items: &[Value],
    smallest: bool,
    line: i32,
    column: i32,
) -> Result<Value, Diagnostic> {
    let Some(mut best) = items.first() else {
        return Err(fail(
            if smallest {
                "min() arg is an empty sequence"
            } else {
                "max() arg is an empty sequence"
            },
            line,
            column,
        ));
    };
    for candidate in &items[1..] {
        let better = if smallest {
            sort_less(candidate, best, line, column)?
        } else {
            sort_less(best, candidate, line, column)?
        };
        if better {
            best = candidate;
        }
    }
    Ok(best.clone())
}

fn numeric_sum(items: &[Value]) -> Value {
    if items.iter().any(|item| matches!(item, Value::Float(_))) {
        Value::Float(items.iter().filter_map(numeric).sum())
    } else {
        Value::Int(
            items
                .iter()
                .filter_map(|item| match item {
                    Value::Int(value) => Some(*value),
                    _ => None,
                })
                .fold(0_i64, i64::wrapping_add),
        )
    }
}

/// Dispatch one builtin. `None` means "not implemented here".
pub fn call(
    name: &str,
    args: &[Value],
    line: i32,
    column: i32,
) -> Result<Option<Value>, Diagnostic> {
    if let Some(value) = crate::sync::call(name, args, line, column)? {
        return Ok(Some(value));
    }
    if let Some(value) = crate::filesystem::call(name, args, line, column)? {
        return Ok(Some(value));
    }
    if let Some(value) = crate::memory::call(name, args, line, column)? {
        return Ok(Some(value));
    }
    if let Some(value) = crate::process::call(name, args, line, column)? {
        return Ok(Some(value));
    }
    if let Some(value) = crate::network::call(name, args, line, column)? {
        return Ok(Some(value));
    }
    if let Some(value) = crate::ffi::call(name, args, line, column)? {
        return Ok(Some(value));
    }
    if let Some(value) = crate::native_module::call(name, args, line, column)? {
        return Ok(Some(value));
    }
    if let Some(value) = crate::tasks::call(name, args, line, column)? {
        return Ok(Some(value));
    }
    if let Some(value) = crate::sound::call(name, args, line, column)? {
        return Ok(Some(value));
    }
    let value = match name {
        "bundledFile" => {
            if args.len() != 1 || as_str(&args[0]).is_none() {
                return Err(fail(
                    "bundledFile(name) expects a string file name",
                    line,
                    column,
                ));
            }
            Value::Str(bundled_asset_path(as_str(&args[0]).unwrap()))
        }
        "bundledFiles" => {
            arity(args, 0, "bundledFiles() takes no arguments", line, column)?;
            Value::List(Rc::new(
                bundled_asset_names().into_iter().map(Value::Str).collect(),
            ))
        }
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
            if args.len() != 1 {
                return Err(fail("sizeOf(typeName) expects one string", line, column));
            }
            let Value::Str(type_name) = &args[0] else {
                return Err(fail("sizeOf(typeName) expects one string", line, column));
            };
            let size = match type_name.as_str() {
                "char" => Some(std::mem::size_of::<std::ffi::c_char>()),
                "short" => Some(std::mem::size_of::<std::ffi::c_short>()),
                "int" => Some(std::mem::size_of::<std::ffi::c_int>()),
                "long" => Some(std::mem::size_of::<std::ffi::c_long>()),
                "long long" => Some(std::mem::size_of::<std::os::raw::c_longlong>()),
                "float" => Some(std::mem::size_of::<f32>()),
                "double" => Some(std::mem::size_of::<f64>()),
                "void*" => Some(std::mem::size_of::<usize>()),
                "size_t" | "uintptr_t" => Some(std::mem::size_of::<usize>()),
                "int8" | "uint8" => Some(std::mem::size_of::<u8>()),
                "int16" | "uint16" => Some(std::mem::size_of::<u16>()),
                "int32" | "uint32" => Some(std::mem::size_of::<u32>()),
                "int64" | "uint64" => Some(std::mem::size_of::<u64>()),
                _ => None,
            };
            Value::Int(
                size.ok_or_else(|| fail(format!("unknown C type '{type_name}'"), line, column))?
                    as i64,
            )
        }
        "memoryTypeSize" | "memoryTypeAlignment" | "nativeTypeAlignment" => {
            if args.len() != 1 {
                return Err(fail(
                    if name == "memoryTypeSize" {
                        "memoryTypeSize(type) expects one string"
                    } else {
                        "memoryTypeAlignment(type) expects one string"
                    },
                    line,
                    column,
                ));
            }
            let Value::Str(type_name) = &args[0] else {
                return Err(fail(
                    if name == "memoryTypeSize" {
                        "memoryTypeSize(type) expects one string"
                    } else {
                        "memoryTypeAlignment(type) expects one string"
                    },
                    line,
                    column,
                ));
            };
            let Some((size, is_float)) = memory_type_info(type_name) else {
                return Err(fail(
                    format!("unknown memory type '{type_name}'"),
                    line,
                    column,
                ));
            };
            let value = if name == "memoryTypeSize" {
                size
            } else if is_float && size == 4 {
                std::mem::align_of::<f32>()
            } else if is_float {
                std::mem::align_of::<f64>()
            } else {
                size
            };
            Value::Int(value as i64)
        }
        "memoryStructSize"
        | "nativeStructSize"
        | "memoryStructAlignment"
        | "nativeStructAlignment"
        | "memoryStructFieldCount"
        | "nativeStructFieldCount" => {
            let layout = memory_struct_layout(args, line, column)?;
            let value = match name {
                "memoryStructSize" | "nativeStructSize" => layout.size,
                "memoryStructAlignment" | "nativeStructAlignment" => layout.alignment,
                _ => layout.fields.len(),
            };
            Value::Int(value as i64)
        }
        "memoryStructFieldOffset"
        | "nativeStructFieldOffset"
        | "memoryStructFieldSize"
        | "nativeStructFieldSize"
        | "memoryStructFieldType"
        | "nativeStructFieldType" => {
            if args.len() != 2 {
                return Err(fail(
                    "struct field query expects a layout string and a field name",
                    line,
                    column,
                ));
            }
            let (Value::Str(layout_text), Value::Str(field_name)) = (&args[0], &args[1]) else {
                return Err(fail(
                    "struct field query expects a layout string and a field name",
                    line,
                    column,
                ));
            };
            let layout = parse_memory_struct_layout(layout_text, line, column)?;
            let Some(field) = layout.fields.iter().find(|field| field.name == *field_name) else {
                return Err(fail(
                    format!("struct has no field '{field_name}'"),
                    line,
                    column,
                ));
            };
            match name {
                "memoryStructFieldOffset" | "nativeStructFieldOffset" => {
                    Value::Int(field.offset as i64)
                }
                "memoryStructFieldSize" | "nativeStructFieldSize" => Value::Int(field.size as i64),
                _ => Value::Str(field.type_name.clone()),
            }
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
            Value::Str(
                text.chars()
                    .map(|c| {
                        if c.is_ascii() {
                            c.to_ascii_uppercase()
                        } else {
                            c
                        }
                    })
                    .collect(),
            )
        }
        "lower" => {
            arity(args, 1, "lower() takes exactly 1 argument", line, column)?;
            let Some(text) = as_str(&args[0]) else {
                return Err(fail("lower() expects a string", line, column));
            };
            Value::Str(
                text.chars()
                    .map(|c| {
                        if c.is_ascii() {
                            c.to_ascii_lowercase()
                        } else {
                            c
                        }
                    })
                    .collect(),
            )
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
        "listJsonArray" => {
            if args.len() != 1 || as_list(&args[0]).is_none() {
                return Err(fail("listJsonArray(list) expects a list", line, column));
            }
            Value::Str(json_value(&args[0]))
        }
        "listJsonObject" => {
            let Some(items) = args.first().and_then(as_list) else {
                return Err(fail(
                    "listJsonObject(list) expects a flat key/value list",
                    line,
                    column,
                ));
            };
            if args.len() != 1 {
                return Err(fail(
                    "listJsonObject(list) expects a flat key/value list",
                    line,
                    column,
                ));
            }
            if items.len() % 2 != 0 {
                return Err(fail(
                    "listJsonObject() requires an even-length list (key, value, key, value, ...)",
                    line,
                    column,
                ));
            }
            let fields = items
                .chunks(2)
                .map(|pair| {
                    format!(
                        "{}: {}",
                        json_string(&json_key(&pair[0])),
                        json_value(&pair[1])
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            Value::Str(format!("{{{fields}}}"))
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
        | "tupleAll" | "tupleUnique" | "tupleZip" | "tupleJoin" | "tupleJsonArray"
        | "tupleSort" | "tupleSortDesc" | "tupleMean" | "tupleFlatten" => {
            call_tuple(name, args, line, column)?
        }
        "asyncSleep" => {
            arity(
                args,
                1,
                "asyncSleep(seconds) expects a single numeric argument",
                line,
                column,
            )?;
            let Some(seconds) = numeric(&args[0]) else {
                return Err(fail(
                    "asyncSleep(seconds) expects a single numeric argument",
                    line,
                    column,
                ));
            };
            if seconds < 0.0 {
                return Err(fail(
                    "asyncSleep(seconds) expects a non-negative duration",
                    line,
                    column,
                ));
            }
            std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
            Value::None
        }
        "nativeThreadYield" => {
            if args.len() > 1 || args.first().is_some_and(|value| numeric(value).is_none()) {
                return Err(fail(
                    "nativeThreadYield(seconds?) expects an optional number",
                    line,
                    column,
                ));
            }
            let seconds = args.first().map_or(0.0, |value| {
                numeric(value).expect("nativeThreadYield argument validated")
            });
            if seconds < 0.0 {
                return Err(fail(
                    "nativeThreadYield(seconds?) expects a non-negative duration",
                    line,
                    column,
                ));
            }
            if seconds > 0.0 {
                std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
            } else {
                std::thread::yield_now();
            }
            Value::None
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

pub(crate) fn memory_type_info(name: &str) -> Option<(usize, bool)> {
    match name {
        "byte" | "int8" | "uint8" => Some((1, false)),
        "int16" | "uint16" => Some((2, false)),
        "int32" | "uint32" => Some((4, false)),
        "int64" | "uint64" => Some((8, false)),
        "float32" => Some((4, true)),
        "float64" => Some((8, true)),
        _ => None,
    }
}

#[derive(Clone)]
pub(crate) struct MemoryStructField {
    pub(crate) type_name: String,
    pub(crate) name: String,
    pub(crate) offset: usize,
    pub(crate) size: usize,
}

#[derive(Clone)]
pub(crate) struct MemoryStructLayout {
    pub(crate) fields: Vec<MemoryStructField>,
    pub(crate) size: usize,
    pub(crate) alignment: usize,
}

fn memory_struct_layout(
    args: &[Value],
    line: i32,
    column: i32,
) -> Result<MemoryStructLayout, Diagnostic> {
    let Some(Value::Str(layout)) = args.first() else {
        return Err(fail(
            "struct layout must be a comma-separated '<type> <name>' string",
            line,
            column,
        ));
    };
    parse_memory_struct_layout(layout, line, column)
}

pub(crate) fn parse_memory_struct_layout(
    layout: &str,
    line: i32,
    column: i32,
) -> Result<MemoryStructLayout, Diagnostic> {
    let mut fields = Vec::new();
    let mut offset = 0_usize;
    let mut struct_alignment = 1_usize;
    for piece in layout.split(',') {
        let token = piece.trim_matches([' ', '\t']);
        if token.is_empty() {
            continue;
        }
        let mut parts = token.split_whitespace();
        let (Some(type_name), Some(name)) = (parts.next(), parts.next()) else {
            return Err(fail(
                format!("struct layout fields look like '<type> <name>': '{token}'"),
                line,
                column,
            ));
        };
        let Some((size, is_float)) = memory_type_info(type_name) else {
            return Err(fail(
                format!("unknown memory type '{type_name}'"),
                line,
                column,
            ));
        };
        if fields
            .iter()
            .any(|field: &MemoryStructField| field.name == name)
        {
            return Err(fail(
                format!("duplicate struct field '{name}'"),
                line,
                column,
            ));
        }
        let alignment = if is_float && size == 4 {
            std::mem::align_of::<f32>()
        } else if is_float {
            std::mem::align_of::<f64>()
        } else {
            size
        };
        offset = offset
            .checked_add(alignment - 1)
            .map(|value| value / alignment * alignment)
            .ok_or_else(|| fail("struct layout is too large", line, column))?;
        fields.push(MemoryStructField {
            type_name: type_name.to_string(),
            name: name.to_string(),
            offset,
            size,
        });
        offset = offset
            .checked_add(size)
            .ok_or_else(|| fail("struct layout is too large", line, column))?;
        struct_alignment = struct_alignment.max(alignment);
    }
    let size = offset
        .checked_add(struct_alignment - 1)
        .map(|value| value / struct_alignment * struct_alignment)
        .ok_or_else(|| fail("struct layout is too large", line, column))?;
    Ok(MemoryStructLayout {
        fields,
        size,
        alignment: struct_alignment,
    })
}

fn call_list(name: &str, args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let value =
        match name {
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
                } else if name == "contains" {
                    "contains(list_or_tuple, value) expects a list or tuple and a value"
                } else {
                    "listContains(list, item) expects a list and a value"
                };
                let items = args.first().and_then(|value| {
                    as_list(value).map(|items| items.as_slice()).or_else(|| {
                        if name == "contains" {
                            as_tuple(value).map(|items| items.as_slice())
                        } else {
                            None
                        }
                    })
                });
                if args.len() != 2 || items.is_none() {
                    return Err(fail(usage, line, column));
                }
                let items = items.unwrap();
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
                    let target = value_to_string(&args[1]);
                    Value::Bool(items.iter().any(|item| value_to_string(item) == target))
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
            "sortList" | "reverseList" | "listFirst" | "listLast" | "listAvg" | "sumOf"
            | "listMin" | "listMax" | "listClear" | "anyOf" | "allOf" => {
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
                let valid_arity = if name == "sortList" {
                    (1..=2).contains(&args.len())
                } else {
                    args.len() == 1
                };
                if !valid_arity || as_list(&args[0]).is_none() {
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
                        sort_values(&mut items, reverse, line, column)?;
                        list_of(items)
                    }
                    "reverseList" => {
                        items.reverse();
                        list_of(items)
                    }
                    "listFirst" => items.first().cloned().ok_or_else(|| {
                        fail("listFirst() called on an empty sequence", line, column)
                    })?,
                    "listLast" => items.last().cloned().ok_or_else(|| {
                        fail("listLast() called on an empty sequence", line, column)
                    })?,
                    "listClear" => list_of(Vec::new()),
                    "listAvg" => {
                        let numbers: Vec<f64> = items.iter().filter_map(numeric).collect();
                        if numbers.is_empty() {
                            Value::Float(0.0)
                        } else {
                            Value::Float(numbers.iter().sum::<f64>() / numbers.len() as f64)
                        }
                    }
                    "sumOf" => numeric_sum(&items),
                    "listMin" => extreme_of(&items, true, line, column)?,
                    "listMax" => extreme_of(&items, false, line, column)?,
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
                        .map(|(a, b)| {
                            Value::Str(format!(
                                "{{\"a\": {}, \"b\": {}}}",
                                json_value(a),
                                json_value(b)
                            ))
                        })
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
                    if !items
                        .iter()
                        .any(|existing| value_to_string(existing) == value_to_string(item))
                    {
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
    let value =
        match name {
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
                let target = value_to_string(&args[1]);
                Value::Bool(
                    as_tuple(&args[0])
                        .unwrap()
                        .iter()
                        .any(|item| value_to_string(item) == target),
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
                    items.first().cloned().ok_or_else(|| {
                        fail("tupleFirst() called on an empty sequence", line, column)
                    })?
                } else {
                    items.last().cloned().ok_or_else(|| {
                        fail("tupleLast() called on an empty sequence", line, column)
                    })?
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
                    "tupleSum" => numeric_sum(items),
                    "tupleMin" => extreme_of(items, true, line, column)?,
                    "tupleMax" => extreme_of(items, false, line, column)?,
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
                    if !items
                        .iter()
                        .any(|existing| value_to_string(existing) == value_to_string(item))
                    {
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
                        .map(|(a, b)| {
                            Value::Str(format!(
                                "{{\"a\": {}, \"b\": {}}}",
                                json_value(a),
                                json_value(b)
                            ))
                        })
                        .collect(),
                ))
            }
            "tupleJsonArray" => {
                if args.len() != 1 || as_tuple(&args[0]).is_none() {
                    return Err(fail("tupleJsonArray(tuple) expects a tuple", line, column));
                }
                Value::Str(json_value(&args[0]))
            }
            "tupleSort" | "tupleSortDesc" => {
                if args.len() != 1 || as_tuple(&args[0]).is_none() {
                    return Err(fail(format!("{name}(tuple) expects a tuple"), line, column));
                }
                let mut items = (**as_tuple(&args[0]).unwrap()).clone();
                sort_values(&mut items, name == "tupleSortDesc", line, column)?;
                Value::Tuple(Rc::new(items))
            }
            "tupleMean" => {
                if args.len() != 1 || as_tuple(&args[0]).is_none() {
                    return Err(fail("tupleMean(tuple) expects a tuple", line, column));
                }
                let numbers: Vec<f64> = as_tuple(&args[0])
                    .unwrap()
                    .iter()
                    .filter_map(numeric)
                    .collect();
                if numbers.is_empty() {
                    Value::Float(0.0)
                } else {
                    Value::Float(numbers.iter().sum::<f64>() / numbers.len() as f64)
                }
            }
            "tupleFlatten" => {
                if args.len() != 1 || as_tuple(&args[0]).is_none() {
                    return Err(fail("tupleFlatten(tuple) expects a tuple", line, column));
                }
                let mut items = Vec::new();
                for item in as_tuple(&args[0]).unwrap().iter() {
                    if let Value::Tuple(nested) = item {
                        items.extend(nested.iter().cloned());
                    } else {
                        items.push(item.clone());
                    }
                }
                Value::Tuple(Rc::new(items))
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
                if args.len() != 3
                    || as_tuple(&args[0]).is_none()
                    || numeric(&args[1]).is_none()
                    || numeric(&args[2]).is_none()
                {
                    return Err(fail(
                        "tupleSlice(tuple, start, stop) expects a tuple and two integer indices",
                        line,
                        column,
                    ));
                }
                let items = as_tuple(&args[0]).unwrap();
                let count = items.len() as i64;
                let normalize = |index: i64| {
                    if index < 0 {
                        (count + index).max(0)
                    } else {
                        index.min(count)
                    }
                };
                let start = normalize(as_int(&args[1], line, column)?) as usize;
                let stop = normalize(as_int(&args[2], line, column)?) as usize;
                Value::Tuple(Rc::new(items[start..stop.max(start)].to_vec()))
            }
            _ => return Ok(Value::None),
        };
    Ok(value)
}

/// Every name the reference interpreter treats as a builtin: its handler table,
/// its unsupported table and the ownership builtins that take variable names.
///
/// This exists so using a builtin as a value reports
/// `builtin 'x' cannot be used as a value`, exactly like `isBuiltinName` in
/// `lynxer/builtins.cpp`, instead of calling it an unknown variable.
static BUILTIN_NAMES: &[&str] = &[
    "allOf",
    "anyOf",
    "assert",
    "asyncGather",
    "asyncPollClose",
    "asyncPollCreate",
    "asyncPollDispatch",
    "asyncPollModify",
    "asyncPollRegister",
    "asyncPollRemove",
    "asyncPollWait",
    "asyncRun",
    "asyncSleep",
    "asyncTimerCancel",
    "asyncTimerCreate",
    "asyncWakeupClose",
    "asyncWakeupCreate",
    "asyncWakeupSignal",
    "atomicAdd",
    "atomicLoad",
    "atomicStore",
    "beingBorrowed",
    "borrowing",
    "bundledFile",
    "bundledFiles",
    "bytesAt",
    "bytesFromHex",
    "bytesLength",
    "bytesOf",
    "bytesToHex",
    "bytesToList",
    "bytesToStr",
    "charAt",
    "charCode",
    "charOf",
    "cleanRawPyxCache",
    "contains",
    "exceptionCode",
    "exceptionInfo",
    "ffiCall",
    "ffiCallback",
    "ffiCloseLibrary",
    "ffiFreeCallback",
    "ffiLoadLibrary",
    "ffiLookup",
    "filesystemChmod",
    "filesystemClose",
    "filesystemLink",
    "filesystemList",
    "filesystemMkdir",
    "filesystemOpen",
    "filesystemRead",
    "filesystemReadLink",
    "filesystemRemove",
    "filesystemRename",
    "filesystemStat",
    "filesystemWrite",
    "float32x4",
    "float64x2",
    "floatOf",
    "foreverDelay",
    "functionAddress",
    "getAddress",
    "getAddressValue",
    "input",
    "inputln",
    "int32x4",
    "int64x2",
    "intOf",
    "listAvg",
    "listClear",
    "listContains",
    "listCount",
    "listExtend",
    "listFirst",
    "listFlatten",
    "listGet",
    "listHead",
    "listIndex",
    "listInsert",
    "listJoin",
    "listJsonArray",
    "listJsonObject",
    "listLast",
    "listMax",
    "listMin",
    "listPop",
    "listPush",
    "listRemove",
    "listRepeat",
    "listSet",
    "listSlice",
    "listTail",
    "listToBytes",
    "listToTuple",
    "listUnique",
    "listZip",
    "lower",
    "memoryAllocate",
    "memoryAllocateZeroed",
    "memoryArrayAllocate",
    "memoryArrayGet",
    "memoryArrayLength",
    "memoryArraySet",
    "memoryArrayView",
    "memoryBlockAllocate",
    "memoryBlockGet",
    "memoryBlockLength",
    "memoryBlockSet",
    "memoryBlockView",
    "memoryCopy",
    "memoryFree",
    "memoryProtect",
    "memoryReadByte",
    "memoryReadEndian",
    "memoryReadFloat32",
    "memoryReadFloat64",
    "memoryReadInt16",
    "memoryReadInt32",
    "memoryReadInt64",
    "memoryReadInt8",
    "memoryReadUInt16",
    "memoryReadUInt32",
    "memoryReadUInt64",
    "memoryReadUInt8",
    "memoryReallocate",
    "memorySet",
    "memoryStructAlignment",
    "memoryStructAllocate",
    "memoryStructFieldCount",
    "memoryStructFieldOffset",
    "memoryStructFieldSize",
    "memoryStructFieldType",
    "memoryStructGet",
    "memoryStructSet",
    "memoryStructSize",
    "memoryTypeAlignment",
    "memoryTypeSize",
    "memoryViewGet",
    "memoryViewLength",
    "memoryViewSet",
    "memoryWriteByte",
    "memoryWriteEndian",
    "memoryWriteFloat32",
    "memoryWriteFloat64",
    "memoryWriteInt16",
    "memoryWriteInt32",
    "memoryWriteInt64",
    "memoryWriteInt8",
    "memoryWriteUInt16",
    "memoryWriteUInt32",
    "memoryWriteUInt64",
    "memoryWriteUInt8",
    "modifyAddressValue",
    "nativeCall",
    "nativeConditionClose",
    "nativeConditionCreate",
    "nativeConditionNotify",
    "nativeConditionNotifyAll",
    "nativeConditionWait",
    "nativeFunctionAddress",
    "nativeHandleAddress",
    "nativeHandleAllocate",
    "nativeHandleFree",
    "nativeHandleIsAlive",
    "nativeModuleClose",
    "nativeModuleConstant",
    "nativeModuleDependencies",
    "nativeModuleError",
    "nativeModuleFunction",
    "nativeModuleLoad",
    "nativeModuleName",
    "nativeModuleType",
    "nativeMutexClose",
    "nativeMutexCreate",
    "nativeMutexLock",
    "nativeMutexTryLock",
    "nativeMutexUnlock",
    "nativeSemaphoreClose",
    "nativeSemaphoreCreate",
    "nativeSemaphorePost",
    "nativeSemaphoreTryWait",
    "nativeSemaphoreWait",
    "nativeStructAlignment",
    "nativeStructAllocate",
    "nativeStructFieldCount",
    "nativeStructFieldOffset",
    "nativeStructFieldSize",
    "nativeStructFieldType",
    "nativeStructGet",
    "nativeStructSet",
    "nativeStructSize",
    "nativeThreadDetach",
    "nativeThreadIsAlive",
    "nativeThreadJoin",
    "nativeThreadJoinAll",
    "nativeThreadStart",
    "nativeThreadStatus",
    "nativeThreadYield",
    "nativeTypeAlignment",
    "networkingAccept",
    "networkingAddress",
    "networkingBind",
    "networkingBlocking",
    "networkingClose",
    "networkingConnect",
    "networkingListen",
    "networkingOpen",
    "networkingOption",
    "networkingReceive",
    "networkingResolve",
    "networkingSend",
    "networkingShutdown",
    "object",
    "overrideMain",
    "print",
    "printf",
    "println",
    "printlnf",
    "processClose",
    "processCloseInput",
    "processPoll",
    "processRead",
    "processSendSignal",
    "processSpawn",
    "processWait",
    "processWrite",
    "raise",
    "warn",
    "errorNamespace",
    "warningNamespace",
    "range",
    "rawPy",
    "rawPyx",
    "replace",
    "returnLength",
    "returnType",
    "reverseList",
    "sentinel",
    "seqFromTo",
    "simdGet",
    "simdLanes",
    "simdLoadFloat32x4",
    "simdLoadFloat64x2",
    "simdLoadInt32x4",
    "simdLoadInt64x2",
    "simdSet",
    "simdSplatFloat32",
    "simdSplatFloat64",
    "simdSplatInt32",
    "simdSplatInt64",
    "simdStoreFloat32x4",
    "simdStoreFloat64x2",
    "simdStoreInt32x4",
    "simdStoreInt64x2",
    "sizeOf",
    "sleep",
    "sortList",
    "soundIsPlaying",
    "soundLoad",
    "soundLoop",
    "soundPause",
    "soundPlay",
    "soundRelease",
    "soundResume",
    "soundSetVolume",
    "soundStop",
    "splitStr",
    "strOf",
    "substring",
    "sumOf",
    "suppressDeprecationWarning",
    "suppressForeverWarning",
    "trim",
    "tupleAll",
    "tupleAny",
    "tupleConcat",
    "tupleContains",
    "tupleCount",
    "tupleCreate",
    "tupleFirst",
    "tupleFlatten",
    "tupleGet",
    "tupleIndex",
    "tupleJoin",
    "tupleJsonArray",
    "tupleLast",
    "tupleLen",
    "tupleMax",
    "tupleMean",
    "tupleMin",
    "tupleReverse",
    "tupleSlice",
    "tupleSort",
    "tupleSortDesc",
    "tupleSum",
    "tupleToList",
    "tupleUnique",
    "tupleZip",
    "unshare",
    "upper",
    "varBorrow",
    "varBorrowMutate",
    "varEndBorrow",
    "varSwapAll",
    "varSwapVal",
    "varTransfer",
    "varTransferMutate",
    "volatileRead",
    "volatileWrite",
];

pub fn is_builtin_name(name: &str) -> bool {
    let bare = name.strip_prefix("global.").unwrap_or(name);
    BUILTIN_NAMES.binary_search(&bare).is_ok()
}

/// Windows parity gate. The Windows C++ build compiles without
/// `LYNXER_POSIX_BUILTINS`: the names in `unsupportedTable()` produce
/// "<name>() is not supported in Lynxer yet", while the whole POSIX-only
/// handler block (native module handles, native sync primitives, ...) is
/// absent and therefore reports "unknown function '<name>'". Mirror that
/// exactly on Windows so the Rust port is byte-identical to the C++ binary.
#[cfg(windows)]
pub fn windows_call_gate(name: &str) -> Option<&'static str> {
    const UNSUPPORTED: &[&str] = &[
        "rawPy",
        "rawPyx",
        "cleanRawPyxCache",
        "asyncRun",
        "asyncGather",
        "asyncPollCreate",
        "asyncPollRegister",
        "asyncPollModify",
        "asyncPollRemove",
        "asyncPollWait",
        "asyncPollDispatch",
        "asyncPollClose",
        "asyncTimerCreate",
        "asyncTimerCancel",
        "asyncWakeupCreate",
        "asyncWakeupSignal",
        "asyncWakeupClose",
        "asyncSleep",
        "ffiLoadLibrary",
        "ffiLookup",
        "ffiCloseLibrary",
        "ffiCall",
        "ffiCallback",
        "ffiFreeCallback",
        "soundLoad",
        "soundPlay",
        "soundLoop",
        "soundStop",
        "soundPause",
        "soundResume",
        "soundSetVolume",
        "soundIsPlaying",
        "soundRelease",
        "nativeThreadStart",
        "nativeThreadJoin",
        "nativeThreadJoinAll",
        "nativeThreadIsAlive",
        "nativeThreadStatus",
        "nativeThreadDetach",
        "nativeThreadYield",
        "processSpawn",
        "processWrite",
        "processCloseInput",
        "processRead",
        "processPoll",
        "processWait",
        "processSendSignal",
        "processClose",
        "filesystemOpen",
        "filesystemRead",
        "filesystemWrite",
        "filesystemClose",
        "filesystemStat",
        "filesystemList",
        "filesystemMkdir",
        "filesystemRemove",
        "filesystemRename",
        "filesystemLink",
        "filesystemReadLink",
        "filesystemChmod",
        "networkingOpen",
        "networkingBind",
        "networkingListen",
        "networkingAccept",
        "networkingConnect",
        "networkingSend",
        "networkingReceive",
        "networkingClose",
        "networkingShutdown",
        "networkingBlocking",
        "networkingOption",
        "networkingResolve",
        "networkingAddress",
    ];
    const POSIX_ONLY: &[&str] = &[
        "nativeMutexCreate",
        "nativeMutexLock",
        "nativeMutexTryLock",
        "nativeMutexUnlock",
        "nativeMutexClose",
        "nativeConditionCreate",
        "nativeConditionWait",
        "nativeConditionNotify",
        "nativeConditionNotifyAll",
        "nativeConditionClose",
        "nativeSemaphoreCreate",
        "nativeSemaphoreWait",
        "nativeSemaphoreTryWait",
        "nativeSemaphorePost",
        "nativeSemaphoreClose",
        "nativeModuleLoad",
        "nativeModuleName",
        "nativeModuleFunction",
        "nativeModuleConstant",
        "nativeModuleType",
        "nativeModuleError",
        "nativeModuleDependencies",
        "nativeModuleClose",
    ];
    if UNSUPPORTED.contains(&name) {
        return Some("unsupported");
    }
    if POSIX_ONLY.contains(&name) {
        return Some("unknown");
    }
    None
}
