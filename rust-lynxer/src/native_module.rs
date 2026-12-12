//! Explicit native-module handle builtins ported from `lynxer/builtins.cpp`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::error::Diagnostic;
use crate::native::NativeModule;
use crate::value::Value;

struct ModuleEntry {
    module: NativeModule,
    name: String,
    path: String,
    error: String,
}

struct ModuleViews {
    functions: HashMap<String, (usize, String)>,
    constants: HashMap<String, i64>,
    types: HashMap<String, String>,
    name: String,
    error: String,
    path: String,
}

thread_local! {
    static MODULES: RefCell<HashMap<i64, ModuleEntry>> = RefCell::new(HashMap::new());
}

fn fail(message: impl Into<String>, line: i32, column: i32) -> Diagnostic {
    Diagnostic::new(message, line, column)
}

fn as_str(value: &Value) -> Option<&str> {
    match value {
        Value::Str(text) | Value::Char(text) => Some(text),
        _ => None,
    }
}

fn handle_arg(value: &Value, operation: &str, line: i32, column: i32) -> Result<i64, Diagnostic> {
    match value {
        Value::Int(handle) if *handle >= 0 => Ok(*handle),
        _ => Err(fail(
            format!("{operation}() expects a native module handle"),
            line,
            column,
        )),
    }
}

fn entry(
    value: &Value,
    operation: &str,
    line: i32,
    column: i32,
) -> Result<(i64, ModuleViews), Diagnostic> {
    let handle = handle_arg(value, operation, line, column)?;
    let found = MODULES.with(|modules| modules.borrow().get(&handle).is_some());
    if !found {
        return Err(fail(
            format!("{operation}() received an unknown native module handle"),
            line,
            column,
        ));
    }
    // Clone the registration tables; the library itself stays in the registry
    // until `nativeModuleClose`.
    let views = MODULES.with(|modules| {
        let modules = modules.borrow();
        let entry = modules.get(&handle).expect("validated module handle");
        ModuleViews {
            functions: entry.module.functions.clone(),
            constants: entry.module.constants.clone(),
            types: entry.module.types.clone(),
            name: entry.name.clone(),
            error: entry.error.clone(),
            path: entry.path.clone(),
        }
    });
    Ok((handle, views))
}

fn load(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 || as_str(&args[0]).is_none() {
        return Err(fail(
            "nativeModuleLoad(path) expects a shared-object path",
            line,
            column,
        ));
    }
    let path = as_str(&args[0]).unwrap();
    let module = crate::native::load(path).map_err(|error| {
        if let Some(detail) = error.strip_prefix("native module lifecycle failure: ") {
            fail(
                format!("native module lifecycle failure: {detail}"),
                line,
                column,
            )
        } else {
            fail(format!("nativeModuleLoad() failed: {error}"), line, column)
        }
    })?;
    let handle = MODULES.with(|modules| {
        let mut modules = modules.borrow_mut();
        let handle = 1 + modules.len() as i64;
        modules.insert(
            handle,
            ModuleEntry {
                name: crate::module::module_name(path),
                path: path.to_string(),
                error: String::new(),
                module,
            },
        );
        handle
    });
    let addresses: Vec<usize> = MODULES.with(|modules| {
        modules
            .borrow()
            .get(&handle)
            .unwrap()
            .module
            .functions
            .values()
            .map(|(address, _)| *address)
            .collect()
    });
    for address in addresses {
        crate::ffi::register_symbol(address, handle as usize);
    }
    crate::ffi::register_library(handle as usize);
    Ok(Value::Int(handle))
}

fn module_name_builtin(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "nativeModuleName(handle) expects a native module handle",
            line,
            column,
        ));
    }
    let (_, entry) = entry(&args[0], "nativeModuleName", line, column)?;
    Ok(Value::Str(entry.name))
}

fn named_lookup(
    args: &[Value],
    operation: &str,
    table: &str,
    line: i32,
    column: i32,
) -> Result<Value, Diagnostic> {
    let usage = format!("{operation}(handle, name) expects a handle and a name");
    if args.len() != 2 || as_str(&args[1]).is_none() {
        return Err(fail(usage, line, column));
    }
    let (_, entry) = entry(&args[0], operation, line, column)?;
    let name = as_str(&args[1]).unwrap();
    match table {
        "function" => entry
            .functions
            .get(name)
            .map(|(address, _)| Value::Int(*address as i64)),
        "constant" => entry.constants.get(name).map(|value| Value::Int(*value)),
        _ => entry
            .types
            .get(name)
            .map(|layout| Value::Str(layout.clone())),
    }
    .ok_or_else(|| {
        fail(
            format!("{operation}() found no registered {table} '{name}'"),
            line,
            column,
        )
    })
}

fn error(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "nativeModuleError(handle) expects a native module handle",
            line,
            column,
        ));
    }
    let (_, entry) = entry(&args[0], "nativeModuleError", line, column)?;
    Ok(Value::Str(entry.error))
}

fn dependencies(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "nativeModuleDependencies(handle) expects a native module handle",
            line,
            column,
        ));
    }
    let (_, entry) = entry(&args[0], "nativeModuleDependencies", line, column)?;
    let names = elf_needed(&entry.path).unwrap_or_default();
    Ok(Value::List(Rc::new(
        names.into_iter().map(Value::Str).collect(),
    )))
}

fn close(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "nativeModuleClose(handle) expects a native module handle",
            line,
            column,
        ));
    }
    let handle = handle_arg(&args[0], "nativeModuleClose", line, column)?;
    let removed = MODULES.with(|modules| modules.borrow_mut().remove(&handle));
    if removed.is_none() {
        return Err(fail(
            "nativeModuleClose() received an unknown native module handle",
            line,
            column,
        ));
    }
    crate::ffi::unregister_library(handle as usize);
    Ok(Value::Int(0))
}

/// Read `DT_NEEDED` names from an ELF64 object. The path is stored with the
/// module entry so the list reflects the file that was actually loaded.
fn elf_needed(path: &str) -> Option<Vec<String>> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() < 64 || &bytes[..4] != b"\x7fELF" || bytes[4] != 2 || bytes[5] != 1 {
        return None;
    }
    let u16_at = |offset: usize| u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) as usize;
    let u64_at = |offset: usize| -> Option<usize> {
        if offset.checked_add(8)? > bytes.len() {
            return None;
        }
        Some(u64::from_le_bytes(bytes[offset..offset + 8].try_into().ok()?) as usize)
    };
    let phoff = u64_at(32)?;
    let phentsize = u16_at(54);
    let phnum = u16_at(56);
    let mut dynamic = None;
    let mut loads = Vec::new();
    for index in 0..phnum {
        let header = phoff + index * phentsize;
        if header + 56 > bytes.len() {
            return None;
        }
        let kind = u32::from_le_bytes(bytes[header..header + 4].try_into().ok()?);
        let offset = u64_at(header + 8)?;
        let vaddr = u64_at(header + 16)?;
        let filesz = u64_at(header + 32)?;
        if kind == 2 {
            dynamic = Some((offset, filesz));
        } else if kind == 1 {
            loads.push((vaddr, offset, filesz));
        }
    }
    let (offset, size) = dynamic?;
    let mut strtab = None;
    let mut needed = Vec::new();
    let mut cursor = offset;
    while cursor + 16 <= offset + size && cursor + 16 <= bytes.len() {
        let tag = u64_at(cursor)?;
        let value = u64_at(cursor + 8)?;
        if tag == 1 {
            needed.push(value);
        } else if tag == 5 {
            strtab = Some(value);
        } else if tag == 0 {
            break;
        }
        cursor += 16;
    }
    let strtab = strtab?;
    let file_offset = loads.iter().find_map(|(vaddr, offset, filesz)| {
        if strtab >= *vaddr && strtab - *vaddr < *filesz {
            Some(offset + (strtab - *vaddr))
        } else {
            None
        }
    })?;
    let names = needed
        .into_iter()
        .filter_map(|offset| {
            let begin = file_offset.checked_add(offset)?;
            let end = begin + bytes[begin..].iter().position(|byte| *byte == 0)?;
            Some(String::from_utf8_lossy(&bytes[begin..end]).into_owned())
        })
        .collect();
    Some(names)
}

/// Dispatch a native-module builtin, returning `None` for other names.
pub fn call(
    name: &str,
    args: &[Value],
    line: i32,
    column: i32,
) -> Result<Option<Value>, Diagnostic> {
    let value = match name {
        "nativeModuleLoad" => load(args, line, column)?,
        "nativeModuleName" => module_name_builtin(args, line, column)?,
        "nativeModuleFunction" => {
            named_lookup(args, "nativeModuleFunction", "function", line, column)?
        }
        "nativeModuleConstant" => {
            named_lookup(args, "nativeModuleConstant", "constant", line, column)?
        }
        "nativeModuleType" => named_lookup(args, "nativeModuleType", "type", line, column)?,
        "nativeModuleError" => error(args, line, column)?,
        "nativeModuleDependencies" => dependencies(args, line, column)?,
        "nativeModuleClose" => close(args, line, column)?,
        _ => return Ok(None),
    };
    Ok(Some(value))
}
