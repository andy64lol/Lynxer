//! Managed process builtins ported from `lynxer/builtins.cpp`.
//!
//! Each child owns three pipes (stdin/stdout/stderr). Handles are integers so
//! they behave exactly like the C++ registry handles, including the wording of
//! "unknown process handle" diagnostics.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::error::Diagnostic;
use crate::value::Value;

#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;

struct ManagedProcess {
    child: Child,
    input: Option<ChildStdin>,
    output: Option<ChildStdout>,
    error: Option<ChildStderr>,
    status: Option<i64>,
}

fn processes() -> &'static Mutex<HashMap<i64, ManagedProcess>> {
    static REGISTRY: std::sync::LazyLock<Mutex<HashMap<i64, ManagedProcess>>> =
        std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
    &REGISTRY
}

fn next_handle() -> i64 {
    static NEXT: AtomicI64 = AtomicI64::new(1);
    NEXT.fetch_add(1, Ordering::SeqCst)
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

fn as_list(value: &Value) -> Option<&std::rc::Rc<Vec<Value>>> {
    if let Value::List(items) = value {
        Some(items)
    } else {
        None
    }
}

fn as_int(value: &Value) -> Option<i64> {
    match value {
        Value::Int(number) => Some(*number),
        Value::UInt64(number) if *number <= i64::MAX as u64 => Some(*number as i64),
        _ => None,
    }
}

fn nonnegative_int(value: &Value) -> Option<i64> {
    match value {
        Value::Int(number) if *number >= 0 => Some(*number),
        Value::UInt64(number) => Some(*number as i64),
        _ => None,
    }
}

fn timeout(value: &Value) -> Option<f64> {
    match value {
        Value::Int(number) if *number >= 0 => Some(*number as f64),
        Value::UInt64(number) => Some(*number as f64),
        Value::Float(number) if *number >= 0.0 && number.is_finite() => Some(*number),
        _ => None,
    }
}

/// C++ reports errno using `strerror` text without Rust's `(os error N)` tag.
fn errno_text(error: &std::io::Error) -> (i32, String) {
    let code = error.raw_os_error().unwrap_or(0);
    let rendered = error.to_string();
    let text = match rendered.rfind(" (os error ") {
        Some(index) if rendered.ends_with(')') => rendered[..index].to_string(),
        _ => rendered,
    };
    (code, text)
}

fn errno_message(operation: &str, error: &std::io::Error, line: i32, column: i32) -> Diagnostic {
    let (code, text) = errno_text(error);
    fail(
        format!("{operation}() failed: [Errno {code}] {text}"),
        line,
        column,
    )
}

fn spawn(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    const USAGE: &str =
        "processSpawn(command, arguments, environment?) expects a command and a list of string arguments";
    if args.len() < 2 || args.len() > 3 || as_str(&args[0]).is_none() {
        return Err(fail(USAGE, line, column));
    }
    let Some(argument_list) = as_list(&args[1]) else {
        return Err(fail(USAGE, line, column));
    };
    let mut arguments = Vec::new();
    for element in argument_list.iter() {
        let Some(text) = as_str(element) else {
            return Err(fail(USAGE, line, column));
        };
        arguments.push(text.to_string());
    }

    let mut command = Command::new(as_str(&args[0]).unwrap());
    command.args(&arguments);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if args.len() == 3 {
        let Some(overrides) = as_list(&args[2]) else {
            return Err(fail(
                "processSpawn environment must be a list of KEY=VALUE strings",
                line,
                column,
            ));
        };
        let mut environment: HashMap<String, String> = std::env::vars().collect();
        for element in overrides.iter() {
            let Some(item) = as_str(element) else {
                return Err(fail(
                    "processSpawn environment must be a list of KEY=VALUE strings",
                    line,
                    column,
                ));
            };
            let Some(equals) = item.find('=') else {
                return Err(fail(
                    "processSpawn environment must be a list of KEY=VALUE strings",
                    line,
                    column,
                ));
            };
            if equals == 0 {
                return Err(fail(
                    "processSpawn environment keys must not be empty",
                    line,
                    column,
                ));
            }
            environment.insert(item[..equals].to_string(), item[equals + 1..].to_string());
        }
        command.envs(environment);
    }

    let mut child = command.spawn().map_err(|error| {
        let (code, text) = errno_text(&error);
        fail(
            format!(
                "processSpawn() failed: [Errno {code}] {text}: '{}'",
                as_str(&args[0]).unwrap()
            ),
            line,
            column,
        )
    })?;
    let process = ManagedProcess {
        input: child.stdin.take(),
        output: child.stdout.take(),
        error: child.stderr.take(),
        child,
        status: None,
    };
    let handle = next_handle();
    processes()
        .lock()
        .expect("process registry")
        .insert(handle, process);
    Ok(Value::Int(handle))
}

fn handle_arg(value: &Value, operation: &str, line: i32, column: i32) -> Result<i64, Diagnostic> {
    as_int(value).ok_or_else(|| {
        fail(
            format!("process{operation}() received an unknown process handle"),
            line,
            column,
        )
    })
}

fn with_process<T>(
    handle_value: &Value,
    operation: &str,
    line: i32,
    column: i32,
    action: impl FnOnce(&mut ManagedProcess, i64) -> Result<T, Diagnostic>,
) -> Result<T, Diagnostic> {
    let handle = handle_arg(handle_value, operation, line, column)?;
    let mut registry = processes().lock().expect("process registry");
    let process = registry.get_mut(&handle).ok_or_else(|| {
        fail(
            format!("process{operation}() received an unknown process handle"),
            line,
            column,
        )
    })?;
    action(process, handle)
}

/// Non-blocking status check, reaping an exited child just like `pollProcess`.
fn poll(process: &mut ManagedProcess, line: i32, column: i32) -> Result<i64, Diagnostic> {
    if let Some(status) = process.status {
        return Ok(status);
    }
    let outcome = process
        .child
        .try_wait()
        .map_err(|error| fail(format!("processPoll() failed: {error}"), line, column))?;
    if let Some(status) = outcome {
        #[cfg(unix)]
        let decoded = if let Some(signal) = status.signal() {
            -(signal as i64)
        } else {
            status.code().unwrap_or(0) as i64
        };
        #[cfg(not(unix))]
        let decoded = status.code().unwrap_or(0) as i64;
        process.status = Some(decoded);
    }
    Ok(process.status.unwrap_or(-1))
}

fn write_process(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || as_str(&args[1]).is_none() {
        return Err(fail(
            "processWrite(handle, data) expects a handle and string",
            line,
            column,
        ));
    }
    with_process(&args[0], "Write", line, column, |process, _| {
        let Some(input) = process.input.as_mut() else {
            return Err(fail(
                "processWrite() failed: write to closed file",
                line,
                column,
            ));
        };
        let data = as_str(&args[1]).unwrap().as_bytes();
        input
            .write_all(data)
            .map_err(|error| errno_message("processWrite", &error, line, column))?;
        Ok(Value::Int(data.len() as i64))
    })
}

fn close_input(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "processCloseInput(handle) expects a process handle",
            line,
            column,
        ));
    }
    with_process(&args[0], "CloseInput", line, column, |process, _| {
        process.input.take();
        Ok(Value::Int(0))
    })
}

fn read_process(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    const USAGE: &str =
        "processRead(handle, stream, maxBytes) expects stdout/stderr and a non-negative byte count";
    if args.len() != 3
        || as_str(&args[1]).is_none_or(|stream| stream != "stdout" && stream != "stderr")
        || nonnegative_int(&args[2]).is_none()
    {
        return Err(fail(USAGE, line, column));
    }
    let stdout = as_str(&args[1]).unwrap() == "stdout";
    let wanted = nonnegative_int(&args[2]).unwrap() as usize;
    with_process(&args[0], "Read", line, column, |process, _| {
        let mut stream: Box<dyn Read + '_> = if stdout {
            match process.output.as_mut() {
                Some(stream) => Box::new(stream),
                None => return Err(fail("processRead() stream is closed", line, column)),
            }
        } else {
            match process.error.as_mut() {
                Some(stream) => Box::new(stream),
                None => return Err(fail("processRead() stream is closed", line, column)),
            }
        };
        let mut bytes = Vec::new();
        let mut buffer = [0u8; 4096];
        while bytes.len() < wanted {
            let chunk = (wanted - bytes.len()).min(buffer.len());
            let count = stream
                .read(&mut buffer[..chunk])
                .map_err(|error| errno_message("processRead", &error, line, column))?;
            if count == 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..count]);
        }
        Ok(Value::Str(String::from_utf8_lossy(&bytes).into_owned()))
    })
}

fn wait_process(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    const USAGE: &str = "processWait(handle, timeoutSeconds) expects a non-negative timeout";
    if args.len() != 2 {
        return Err(fail(USAGE, line, column));
    }
    let Some(seconds) = timeout(&args[1]) else {
        return Err(fail(USAGE, line, column));
    };
    let deadline = Instant::now() + Duration::from_secs_f64(seconds);
    with_process(&args[0], "Wait", line, column, |process, _| loop {
        let status = poll(process, line, column)?;
        if status != -1 || Instant::now() >= deadline {
            return Ok(Value::Int(status));
        }
        std::thread::sleep(Duration::from_millis(1));
    })
}

fn send_signal(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || nonnegative_int(&args[1]).is_none() {
        return Err(fail(
            "processSendSignal(handle, signal) expects a signal number",
            line,
            column,
        ));
    }
    let signal = nonnegative_int(&args[1]).unwrap() as i32;
    with_process(&args[0], "SendSignal", line, column, |process, _| {
        if poll(process, line, column)? != -1 {
            return Err(fail(
                "processSendSignal() process has already exited",
                line,
                column,
            ));
        }
        #[cfg(unix)]
        {
            let pid = process.child.id() as libc::pid_t;
            if unsafe { libc::kill(pid, signal) } != 0 {
                let error = std::io::Error::last_os_error();
                return Err(errno_message("processSendSignal", &error, line, column));
            }
        }
        #[cfg(not(unix))]
        let _ = signal;
        Ok(Value::Int(0))
    })
}

fn close_process(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "processClose(handle) expects a process handle",
            line,
            column,
        ));
    }
    let handle = handle_arg(&args[0], "Close", line, column)?;
    let mut registry = processes().lock().expect("process registry");
    let Some(process) = registry.get_mut(&handle) else {
        return Err(fail(
            "processClose() received an unknown process handle",
            line,
            column,
        ));
    };
    process.input.take();
    process.output.take();
    process.error.take();
    if poll(process, line, column)? == -1 {
        #[cfg(unix)]
        {
            let pid = process.child.id() as libc::pid_t;
            unsafe { libc::kill(pid, libc::SIGTERM) };
            for _ in 0..200 {
                if poll(process, line, column)? != -1 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            if poll(process, line, column)? == -1 {
                unsafe { libc::kill(pid, libc::SIGKILL) };
                let _ = process.child.wait();
                process.status = Some(-(libc::SIGKILL as i64));
            }
        }
        #[cfg(not(unix))]
        {
            let _ = process.child.kill();
            let _ = process.child.wait();
            process.status = Some(-1);
        }
    }
    registry.remove(&handle);
    Ok(Value::Int(0))
}

/// Dispatch a managed-process builtin, returning `None` for other names.
pub fn call(
    name: &str,
    args: &[Value],
    line: i32,
    column: i32,
) -> Result<Option<Value>, Diagnostic> {
    let value = match name {
        "processSpawn" => spawn(args, line, column)?,
        "processWrite" => write_process(args, line, column)?,
        "processCloseInput" => close_input(args, line, column)?,
        "processRead" => read_process(args, line, column)?,
        "processPoll" => {
            if args.len() != 1 {
                return Err(fail(
                    "processPoll(handle) expects a process handle",
                    line,
                    column,
                ));
            }
            with_process(&args[0], "Poll", line, column, |process, _| {
                Ok(Value::Int(poll(process, line, column)?))
            })?
        }
        "processWait" => wait_process(args, line, column)?,
        "processSendSignal" => send_signal(args, line, column)?,
        "processClose" => close_process(args, line, column)?,
        _ => return Ok(None),
    };
    Ok(Some(value))
}
