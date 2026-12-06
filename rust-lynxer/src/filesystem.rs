use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::error::Diagnostic;
use crate::value::Value;

const MAX_FILE_READ: usize = 256 * 1024 * 1024;

fn fail(message: impl Into<String>, line: i32, column: i32) -> Diagnostic {
    Diagnostic::new(message, line, column)
}

fn file_handles() -> &'static Mutex<HashMap<i64, File>> {
    static HANDLES: OnceLock<Mutex<HashMap<i64, File>>> = OnceLock::new();
    HANDLES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_file_handle() -> i64 {
    static NEXT_HANDLE: AtomicI64 = AtomicI64::new(1);
    NEXT_HANDLE.fetch_add(1, Ordering::Relaxed)
}

/// Native descriptor behind a managed file handle, used by async poll.
#[cfg(unix)]
pub fn resource_fd(value: &Value) -> Option<libc::c_int> {
    use std::os::unix::io::AsRawFd;
    let handle = int(value)?;
    file_handles()
        .lock()
        .ok()?
        .get(&handle)
        .map(|file| file.as_raw_fd())
}

fn errno_error(operation: &str, error: std::io::Error, line: i32, column: i32) -> Diagnostic {
    let code = error.raw_os_error().unwrap_or(0);
    let suffix = format!(" (os error {code})");
    let message = error.to_string();
    let message = message.strip_suffix(&suffix).unwrap_or(&message);
    fail(
        format!("{operation}() failed: [{code}] {message}"),
        line,
        column,
    )
}

fn int(value: &Value) -> Option<i64> {
    match value {
        Value::Int(value) => Some(*value),
        Value::UInt64(value) => Some(*value as i64),
        _ => None,
    }
}

fn as_path<'a>(
    args: &'a [Value],
    index: usize,
    usage: &str,
    line: i32,
    column: i32,
) -> Result<&'a str, Diagnostic> {
    args.get(index)
        .and_then(|value| match value {
            Value::Str(path) => Some(path.as_str()),
            _ => None,
        })
        .ok_or_else(|| fail(usage, line, column))
}

fn require_file(
    handles: &HashMap<i64, File>,
    value: &Value,
    name: &str,
    line: i32,
    column: i32,
) -> Result<i64, Diagnostic> {
    let Some(handle) = int(value).filter(|handle| *handle >= 0) else {
        return Err(fail(
            format!("{name}() expects a file handle"),
            line,
            column,
        ));
    };
    if !handles.contains_key(&handle) {
        return Err(fail(
            format!("{name}() received an unknown or closed file handle"),
            line,
            column,
        ));
    }
    Ok(handle)
}

fn open(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let usage = "filesystemOpen(path, mode, permissions?) expects strings and an optional integer";
    if !(args.len() == 2 || args.len() == 3)
        || !matches!(args[0], Value::Str(_))
        || !matches!(args[1], Value::Str(_))
        || (args.len() == 3 && int(&args[2]).is_none_or(|mode| mode < 0))
    {
        return Err(fail(usage, line, column));
    }
    let path = as_path(args, 0, usage, line, column)?;
    let mode = as_path(args, 1, usage, line, column)?;
    let mut options = OpenOptions::new();
    match mode {
        "r" => {
            options.read(true);
        }
        "w" => {
            options.write(true).create(true).truncate(true);
        }
        "a" => {
            options.write(true).create(true).append(true);
        }
        "r+" => {
            options.read(true).write(true);
        }
        "w+" => {
            options.read(true).write(true).create(true).truncate(true);
        }
        "a+" => {
            options.read(true).append(true).create(true);
        }
        _ => {
            return Err(fail(
                "filesystemOpen() mode must be r, w, a, r+, w+, or a+",
                line,
                column,
            ));
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(
            args.get(2)
                .and_then(int)
                .map_or(0o666, |permissions| permissions as u32),
        );
    }
    let file = options
        .open(path)
        .map_err(|error| errno_error("filesystemOpen", error, line, column))?;
    let handle = next_file_handle();
    file_handles()
        .lock()
        .expect("filesystem handle mutex poisoned")
        .insert(handle, file);
    Ok(Value::Int(handle))
}

fn read(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || int(&args[1]).is_none_or(|count| count < 0) {
        return Err(fail(
            "filesystemRead(handle, maxBytes) expects a non-negative byte count",
            line,
            column,
        ));
    }
    let max_bytes = int(&args[1]).expect("byte count validated") as usize;
    if max_bytes > MAX_FILE_READ {
        return Err(fail(
            "filesystemRead() failed: [12] Cannot allocate memory",
            line,
            column,
        ));
    }
    let mut handles = file_handles()
        .lock()
        .expect("filesystem handle mutex poisoned");
    let handle = require_file(&handles, &args[0], "filesystemRead", line, column)?;
    let mut buffer = vec![0; max_bytes];
    let count = handles
        .get_mut(&handle)
        .expect("validated file handle must remain open")
        .read(&mut buffer)
        .map_err(|error| errno_error("filesystemRead", error, line, column))?;
    buffer.truncate(count);
    Ok(Value::Str(String::from_utf8_lossy(&buffer).into_owned()))
}

fn write(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || !matches!(args[1], Value::Str(_)) {
        return Err(fail(
            "filesystemWrite(handle, data) expects a file handle and string",
            line,
            column,
        ));
    }
    let mut handles = file_handles()
        .lock()
        .expect("filesystem handle mutex poisoned");
    let handle = require_file(&handles, &args[0], "filesystemWrite", line, column)?;
    let Value::Str(data) = &args[1] else {
        unreachable!("argument type checked above")
    };
    let count = handles
        .get_mut(&handle)
        .expect("validated file handle must remain open")
        .write(data.as_bytes())
        .map_err(|error| errno_error("filesystemWrite", error, line, column))?;
    Ok(Value::Int(count as i64))
}

fn close(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "filesystemClose(handle) expects a file handle",
            line,
            column,
        ));
    }
    let mut handles = file_handles()
        .lock()
        .expect("filesystem handle mutex poisoned");
    let handle = require_file(&handles, &args[0], "filesystemClose", line, column)?;
    handles.remove(&handle);
    Ok(Value::Int(0))
}

fn stat(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let path = as_path(
        args,
        0,
        "filesystemStat(path) expects a path string",
        line,
        column,
    )?;
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| errno_error("filesystemStat", error, line, column))?;
    let kind = if metadata.file_type().is_symlink() {
        "symlink"
    } else if metadata.is_file() {
        "file"
    } else if metadata.is_dir() {
        "dir"
    } else {
        "other"
    };
    #[cfg(unix)]
    let (mode, modified, accessed, changed) = {
        use std::os::unix::fs::MetadataExt;
        (
            metadata.mode() & 0o7777,
            metadata.mtime() as f64 + metadata.mtime_nsec() as f64 / 1e9,
            metadata.atime() as f64 + metadata.atime_nsec() as f64 / 1e9,
            metadata.ctime() as f64 + metadata.ctime_nsec() as f64 / 1e9,
        )
    };
    #[cfg(not(unix))]
    let (mode, modified, accessed, changed) = (0, 0.0, 0.0, 0.0);
    Ok(Value::Str(format!(
        "{{\"type\":\"{kind}\",\"size\":{},\"mode\":{mode},\"modifiedTime\":{modified},\"accessTime\":{accessed},\"changeTime\":{changed}}}",
        metadata.len()
    )))
}

fn list(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let path = as_path(
        args,
        0,
        "filesystemList(path) expects a directory path string",
        line,
        column,
    )?;
    let entries =
        fs::read_dir(path).map_err(|error| errno_error("filesystemList", error, line, column))?;
    let mut names = entries
        .map(|entry| {
            entry
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .map_err(|error| errno_error("filesystemList", error, line, column))
        })
        .collect::<Result<Vec<_>, _>>()?;
    names.sort();
    Ok(Value::List(std::rc::Rc::new(
        names.into_iter().map(Value::Str).collect(),
    )))
}

fn mkdir(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let usage = "filesystemMkdir(path, parents?) expects a path and optional boolean";
    if !(args.len() == 1 || args.len() == 2) || !matches!(args[0], Value::Str(_)) {
        return Err(fail(usage, line, column));
    }
    let path = as_path(args, 0, usage, line, column)?;
    let parents = match args.get(1) {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(Value::Int(value)) => *value != 0,
        _ => return Err(fail(usage, line, column)),
    };
    if parents {
        match fs::create_dir_all(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(errno_error("filesystemMkdir", error, line, column)),
        }
    } else {
        fs::create_dir(path)
            .map_err(|error| errno_error("filesystemMkdir", error, line, column))?;
    }
    Ok(Value::Bool(true))
}

fn remove(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let path = as_path(
        args,
        0,
        "filesystemRemove(path) expects a path string",
        line,
        column,
    )?;
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
            fs::remove_dir(path)
        }
        _ => fs::remove_file(path),
    }
    .map_err(|error| errno_error("filesystemRemove", error, line, column))?;
    Ok(Value::Int(0))
}

fn rename(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || !matches!(args[0], Value::Str(_)) || !matches!(args[1], Value::Str(_)) {
        return Err(fail(
            "filesystemRename(source, target) expects two path strings",
            line,
            column,
        ));
    }
    fs::rename(
        as_path(args, 0, "", line, column)?,
        as_path(args, 1, "", line, column)?,
    )
    .map_err(|error| errno_error("filesystemRename", error, line, column))?;
    Ok(Value::Int(0))
}

#[cfg(unix)]
fn link(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    use std::os::unix::fs::symlink;
    let usage = "filesystemLink(source, target, symbolic?) expects paths and an optional boolean";
    if !(args.len() == 2 || args.len() == 3)
        || !matches!(args[0], Value::Str(_))
        || !matches!(args[1], Value::Str(_))
    {
        return Err(fail(usage, line, column));
    }
    let symbolic = match args.get(2) {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(Value::Int(value)) => *value != 0,
        _ => return Err(fail(usage, line, column)),
    };
    let source = as_path(args, 0, usage, line, column)?;
    let target = as_path(args, 1, usage, line, column)?;
    let result = if symbolic {
        symlink(source, target)
    } else {
        fs::hard_link(source, target)
    };
    result.map_err(|error| errno_error("filesystemLink", error, line, column))?;
    Ok(Value::Int(0))
}

fn read_link(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let path = as_path(
        args,
        0,
        "filesystemReadLink(path) expects a path string",
        line,
        column,
    )?;
    let target = fs::read_link(path)
        .map_err(|error| errno_error("filesystemReadLink", error, line, column))?;
    Ok(Value::Str(target.to_string_lossy().into_owned()))
}

#[cfg(unix)]
fn chmod(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    use std::os::unix::fs::PermissionsExt;
    if args.len() != 2 || !matches!(args[0], Value::Str(_)) || int(&args[1]).is_none_or(|v| v < 0) {
        return Err(fail(
            "filesystemChmod(path, mode) expects a path and non-negative integer mode",
            line,
            column,
        ));
    }
    let path = as_path(args, 0, "", line, column)?;
    let mode = int(&args[1]).expect("mode validated") as u32;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|error| errno_error("filesystemChmod", error, line, column))?;
    Ok(Value::Int(0))
}

pub fn call(
    name: &str,
    args: &[Value],
    line: i32,
    column: i32,
) -> Result<Option<Value>, Diagnostic> {
    let value = match name {
        "filesystemOpen" => open(args, line, column)?,
        "filesystemRead" => read(args, line, column)?,
        "filesystemWrite" => write(args, line, column)?,
        "filesystemClose" => close(args, line, column)?,
        "filesystemStat" => stat(args, line, column)?,
        "filesystemList" => list(args, line, column)?,
        "filesystemMkdir" => mkdir(args, line, column)?,
        "filesystemRemove" => remove(args, line, column)?,
        "filesystemRename" => rename(args, line, column)?,
        "filesystemReadLink" => read_link(args, line, column)?,
        #[cfg(unix)]
        "filesystemLink" => link(args, line, column)?,
        #[cfg(unix)]
        "filesystemChmod" => chmod(args, line, column)?,
        _ => return Ok(None),
    };
    Ok(Some(value))
}
