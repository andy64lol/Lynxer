//! Managed `sound*` builtins, mirroring the C++ bridge in `builtins.cpp`.
//!
//! Validation and the live-handle registry live here; audio work is deferred to
//! the bundled `sound.so` stdlib module through `lynxer_module_init_v1`.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::error::Diagnostic;
use crate::native::NativeModule;
use crate::value::Value;

thread_local! {
    static LIVE: RefCell<HashSet<i64>> = RefCell::new(HashSet::new());
    static BACKEND: RefCell<Option<BridgedSound>> = const { RefCell::new(None) };
}

struct BridgedSound {
    _module: NativeModule,
    functions: HashMap<String, (usize, String)>,
}

fn fail(message: impl Into<String>, line: i32, column: i32) -> Diagnostic {
    Diagnostic::new(message, line, column)
}

fn is_number(value: &Value) -> bool {
    matches!(value, Value::Int(_) | Value::UInt64(_) | Value::Float(_) | Value::Bool(_))
}

fn number_of(value: &Value) -> f64 {
    match value {
        Value::Int(number) => *number as f64,
        Value::UInt64(number) => *number as f64,
        Value::Float(number) => *number,
        Value::Bool(flag) => {
            if *flag {
                1.0
            } else {
                0.0
            }
        }
        _ => 0.0,
    }
}

fn as_int_handle(value: &Value) -> Option<i64> {
    match value {
        Value::Int(handle) => Some(*handle),
        Value::UInt64(handle) if *handle <= i64::MAX as u64 => Some(*handle as i64),
        _ => None,
    }
}

fn module_succeeded(result: &Value) -> bool {
    matches!(result, Value::Int(flag) if *flag != 0)
}

fn load_backend(operation: &str, line: i32, column: i32) -> Result<(), Diagnostic> {
    if BACKEND.with(|slot| slot.borrow().is_some()) {
        return Ok(());
    }
    let load_error = || {
        fail(
            format!("cannot load the bundled 'sound.so' backend that '{operation}' needs"),
            line,
            column,
        )
    };
    let resolved =
        crate::module::resolve_native_path(Path::new("."), "sound.so").ok_or_else(load_error)?;
    let display = resolved.display().to_string();
    let module = crate::native::load(&display).map_err(|_| load_error())?;
    let functions = module.functions.clone();
    BACKEND.with(|slot| {
        *slot.borrow_mut() = Some(BridgedSound {
            _module: module,
            functions,
        });
    });
    Ok(())
}

fn call_sound_module(
    operation: &str,
    args: &[Value],
    line: i32,
    column: i32,
) -> Result<Value, Diagnostic> {
    load_backend(operation, line, column)?;
    let (address, signature) = BACKEND.with(|slot| {
        let backend = slot.borrow();
        let backend = backend.as_ref().expect("sound backend loaded");
        backend.functions.get(operation).cloned().ok_or_else(|| {
            fail(
                format!("'sound.so' does not provide '{operation}'"),
                line,
                column,
            )
        })
    })?;
    crate::ffi::call_native(address, &signature, args, line, column)
}

fn require_sound_handle(
    args: &[Value],
    name: &str,
    line: i32,
    column: i32,
) -> Result<i64, Diagnostic> {
    if args.len() != 1 || matches!(args[0], Value::Bool(_)) {
        return Err(fail(
            format!("{name}(handle) expects one handle"),
            line,
            column,
        ));
    }
    let Some(handle) = as_int_handle(&args[0]) else {
        return Err(fail(
            format!("{name}(handle) expects one handle"),
            line,
            column,
        ));
    };
    let alive = LIVE.with(|sounds| sounds.borrow().contains(&handle));
    if !alive {
        return Err(fail(
            format!("{name} received an invalid sound handle"),
            line,
            column,
        ));
    }
    Ok(handle)
}

fn sound_load(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 || !matches!(args[0], Value::Str(_)) {
        return Err(fail(
            "soundLoad(path) expects one string path",
            line,
            column,
        ));
    }
    let Value::Str(path) = &args[0] else {
        unreachable!("validated string path");
    };
    let meta = std::fs::metadata(path);
    if meta.as_ref().map(|info| info.is_file()).unwrap_or(false) == false {
        return Err(fail(
            format!("sound file does not exist: '{path}'"),
            line,
            column,
        ));
    }
    let extension = Path::new(path)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(extension.as_str(), "wav" | "ogg" | "mp3" | "flac") {
        return Err(fail(
            "unsupported sound format; use WAV, OGG, MP3, or FLAC",
            line,
            column,
        ));
    }
    let loaded = call_sound_module("load", &[Value::Str(path.clone())], line, column)?;
    let handle = match loaded {
        Value::Int(handle) if handle >= 0 => handle,
        _ => {
            return Err(fail(
                format!("audio backend failed to load sound: '{path}'"),
                line,
                column,
            ));
        }
    };
    LIVE.with(|sounds| {
        sounds.borrow_mut().insert(handle);
    });
    Ok(Value::Int(handle))
}

fn sound_play(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let handle = require_sound_handle(args, "soundPlay", line, column)?;
    if !module_succeeded(&call_sound_module(
        "play",
        &[Value::Int(handle)],
        line,
        column,
    )?) {
        return Err(fail(
            "audio backend failed to play sound: playback did not start",
            line,
            column,
        ));
    }
    Ok(Value::Int(0))
}

fn sound_loop(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let handle = require_sound_handle(args, "soundLoop", line, column)?;
    if !module_succeeded(&call_sound_module(
        "loop",
        &[Value::Int(handle)],
        line,
        column,
    )?) {
        return Err(fail(
            "audio backend failed to loop sound: playback did not start",
            line,
            column,
        ));
    }
    Ok(Value::Int(0))
}

fn sound_stop(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let handle = require_sound_handle(args, "soundStop", line, column)?;
    let _ = call_sound_module("stop", &[Value::Int(handle)], line, column)?;
    Ok(Value::Int(0))
}

fn sound_pause(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let handle = require_sound_handle(args, "soundPause", line, column)?;
    if !module_succeeded(&call_sound_module(
        "pause",
        &[Value::Int(handle)],
        line,
        column,
    )?) {
        return Err(fail(
            "audio backend failed to pause sound: no player is active",
            line,
            column,
        ));
    }
    Ok(Value::Int(0))
}

fn sound_resume(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let handle = require_sound_handle(args, "soundResume", line, column)?;
    if !module_succeeded(&call_sound_module(
        "resume",
        &[Value::Int(handle)],
        line,
        column,
    )?) {
        return Err(fail(
            "audio backend failed to resume sound: no player is active",
            line,
            column,
        ));
    }
    Ok(Value::Int(0))
}

fn sound_set_volume(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || !is_number(&args[0]) || !is_number(&args[1]) {
        return Err(fail(
            "soundSetVolume(handle, volume) expects numbers",
            line,
            column,
        ));
    }
    let handle = number_of(&args[0]) as i64;
    let alive = LIVE.with(|sounds| sounds.borrow().contains(&handle));
    if !alive {
        return Err(fail(
            "soundSetVolume received an invalid sound handle",
            line,
            column,
        ));
    }
    let volume = number_of(&args[1]);
    if !(volume >= 0.0 && volume <= 1.0) {
        return Err(fail(
            "sound volume must be between 0.0 and 1.0",
            line,
            column,
        ));
    }
    let _ = call_sound_module(
        "setVolume",
        &[Value::Int(handle), Value::Float(volume)],
        line,
        column,
    )?;
    Ok(Value::Int(0))
}

fn sound_is_playing(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let handle = require_sound_handle(args, "soundIsPlaying", line, column)?;
    Ok(Value::Bool(module_succeeded(&call_sound_module(
        "isPlaying",
        &[Value::Int(handle)],
        line,
        column,
    )?)))
}

fn sound_release(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 || !is_number(&args[0]) {
        return Err(fail(
            "soundRelease(handle) expects one handle",
            line,
            column,
        ));
    }
    let handle = number_of(&args[0]) as i64;
    let removed = LIVE.with(|sounds| sounds.borrow_mut().remove(&handle));
    if !removed {
        return Err(fail(
            "soundRelease received an invalid sound handle",
            line,
            column,
        ));
    }
    let _ = call_sound_module("release", &[Value::Int(handle)], line, column)?;
    Ok(Value::Int(0))
}

/// Dispatch a managed-sound builtin, returning `None` for other names.
pub fn call(name: &str, args: &[Value], line: i32, column: i32) -> Result<Option<Value>, Diagnostic> {
    let value = match name {
        "soundLoad" => sound_load(args, line, column)?,
        "soundPlay" => sound_play(args, line, column)?,
        "soundLoop" => sound_loop(args, line, column)?,
        "soundStop" => sound_stop(args, line, column)?,
        "soundPause" => sound_pause(args, line, column)?,
        "soundResume" => sound_resume(args, line, column)?,
        "soundSetVolume" => sound_set_volume(args, line, column)?,
        "soundIsPlaying" => sound_is_playing(args, line, column)?,
        "soundRelease" => sound_release(args, line, column)?,
        _ => return Ok(None),
    };
    Ok(Some(value))
}
