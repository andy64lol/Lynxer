//! A Rust port of the Lynxer interpreter.
//!
//! The lexer is the existing `lynxer_lexer` crate (a fixture-parity port of
//! `lynxer/lexer.cpp`); everything above it is implemented here. The port is
//! intentionally strict: syntax it does not implement fails with an explicit
//! error instead of being accepted with different semantics. See `TODO.md` in
//! this directory for the migration plan and the current coverage.

pub mod ast;
pub mod builtins;
pub mod compiler_ir;
pub mod compiler_opt;
pub mod compiler_elf;
pub mod compiler_codegen_x86_64;
pub mod compiler_codegen_aarch64;
pub mod compiler_codegen_win_x86_64;
pub mod compiler_codegen_win_aarch64;
pub mod compiler_pipeline;
pub mod error;
pub mod ffi;
pub mod filesystem;
pub mod formatter;
pub mod interp;
pub mod lint;
pub mod memory;
pub mod module;
pub mod native_module;
// The managed networking built-ins are POSIX sockets. The C++ reference marks
// them unsupported on non-POSIX hosts, so the port exposes a matching stub
// there instead of failing to compile.
pub mod native;
#[cfg(unix)]
pub mod network;
#[cfg(not(unix))]
#[path = "network_windows.rs"]
pub mod network;
pub mod ops;
pub mod optimizer;
pub mod parser;
pub mod process;
pub mod sound;
pub mod sync;
pub mod tasks;
pub mod types;
pub mod validate;
pub mod value;

use lynxer_lexer::Lexer;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::{
    atomic::{AtomicBool, AtomicI64, Ordering},
    Mutex,
};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);
// Encoded like the C++ shell: zero means "no request", anything else is the
// requested status plus an offset so exit status 0 is distinguishable.
const EXIT_CODE_OFFSET: i64 = 2_147_483_649;
static PENDING_EXIT_CODE: AtomicI64 = AtomicI64::new(0);
thread_local! {
    static NATIVE_THREAD_CALLBACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static EXIT_REQUESTED_ON_CURRENT_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn was_interrupted() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}
pub fn request_interrupt() {
    INTERRUPTED.store(true, Ordering::SeqCst);
}
pub fn clear_interrupted() {
    INTERRUPTED.store(false, Ordering::SeqCst);
}

pub fn enter_native_thread_callback() {
    NATIVE_THREAD_CALLBACK.with(|v| v.set(true));
    EXIT_REQUESTED_ON_CURRENT_THREAD.with(|v| v.set(false));
}

pub fn leave_native_thread_callback() {
    NATIVE_THREAD_CALLBACK.with(|v| v.set(false));
    EXIT_REQUESTED_ON_CURRENT_THREAD.with(|v| v.set(false));
}

/// Record the first process-exit request, like `lynxerHostRequestExit`.
pub fn request_exit(code: i32) {
    let encoded = EXIT_CODE_OFFSET + i64::from(code);
    let _ = PENDING_EXIT_CODE.compare_exchange(0, encoded, Ordering::SeqCst, Ordering::SeqCst);
}

/// Clear a handled exit request so an embedding host can run another program.
pub fn clear_exit_request(code: i32) {
    let encoded = EXIT_CODE_OFFSET + i64::from(code);
    let _ = PENDING_EXIT_CODE.compare_exchange(encoded, 0, Ordering::SeqCst, Ordering::SeqCst);
}

/// The pending process exit status, if a native module requested one.
pub fn pending_exit_code() -> Option<i32> {
    let encoded = PENDING_EXIT_CODE.load(Ordering::SeqCst);
    if encoded == 0 {
        None
    } else {
        Some((encoded - EXIT_CODE_OFFSET) as i32)
    }
}

/// True when the pending exit request should unwind the current thread.
pub fn exit_request_should_unwind() -> Option<i32> {
    let code = pending_exit_code()?;
    if suppress_exit_request_on_current_thread() {
        None
    } else {
        Some(code)
    }
}

pub fn mark_exit_requested_on_current_thread() {
    EXIT_REQUESTED_ON_CURRENT_THREAD.with(|v| v.set(true));
}

pub fn suppress_exit_request_on_current_thread() -> bool {
    NATIVE_THREAD_CALLBACK.with(|cb| cb.get())
        && !EXIT_REQUESTED_ON_CURRENT_THREAD.with(|ex| ex.get())
}

#[cfg(unix)]
extern "C" fn handle_sigint(_: libc::c_int) {
    INTERRUPTED.store(true, Ordering::SeqCst);
}

pub fn install_interrupt_handler() {
    clear_interrupted();
    #[cfg(unix)]
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handle_sigint as *const () as libc::sighandler_t;
        libc::sigemptyset(&mut action.sa_mask);
        // Deliberately no SA_RESTART: a blocking read must return EINTR so the
        // interpreter regains control and can turn it into an InterruptError.
        // Without this, Ctrl-C is ignored while the program waits for stdin.
        action.sa_flags = 0;
        libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut());
    }
}

pub use error::{render_error, render_warning, Diagnostic, Warning};

pub struct ParseReport {
    pub program: ast::Program,
    pub warnings: Vec<Warning>,
}

/// Whether the AST optimizer pass runs for this interpreter. The flag is
/// accepted on the command line (`--no-opt` / `-no-opt`) exactly like the C++
/// CLI's run-time switch; the Rust pass is not wired into execution yet, so the
/// value only gates the diagnostic report.
static OPTIMIZER_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Report whether the optimizer pass is enabled for this run.
pub fn optimizer_enabled() -> bool {
    OPTIMIZER_ENABLED.load(std::sync::atomic::Ordering::SeqCst)
}

/// Disable or enable the AST optimizer for this run.
pub fn set_optimizer_enabled(value: bool) {
    OPTIMIZER_ENABLED.store(value, std::sync::atomic::Ordering::SeqCst);
}

/// Optimizer version reported by the Rust optimizer slice.
pub fn set_program_args(args: Vec<String>) {
    interp::set_program_args(args);
}

pub fn optimizer_version() -> u32 {
    1
}

/// Diagnostic-only optimizer report. Enabled by the `LYNXER_OPT_REPORT`
/// environment variable, mirroring the C++ implementation; it never changes
/// program output.
pub fn report_optimization() {
    if std::env::var("LYNXER_OPT_REPORT").is_err() {
        return;
    }
    let stats = LAST_OPT_STATS
        .lock()
        .ok()
        .and_then(|s| s.clone())
        .unwrap_or_default();
    eprintln!(
        "optimizer: constant folds={}, short-circuits={}, dead branches={}",
        stats.constant_folds, stats.short_circuits, stats.dead_branches
    );
    eprintln!("optimizer: rust slice v{}", optimizer_version());
}

/// Lex and parse a program. The caller prints the warnings; a parse failure is
/// returned as a source-located diagnostic.
pub fn parse_source(source: &str) -> Result<ParseReport, Diagnostic> {
    let tokens = Lexer::new(source)
        .scan()
        .map_err(|error| Diagnostic::new(error.message, error.line, error.column))?;
    let output = parser::Parser::new(tokens).parse()?;
    Ok(ParseReport {
        program: output.program,
        warnings: output.warnings,
    })
}

/// Lex and parse a program with its source path, enabling relative compile-time
/// features such as imported public macros.
pub fn parse_source_from(
    source: &str,
    source_path: &std::path::Path,
) -> Result<ParseReport, Diagnostic> {
    let tokens = Lexer::new(source)
        .scan()
        .map_err(|error| Diagnostic::new(error.message, error.line, error.column))?;
    let output = parser::Parser::new(tokens)
        .with_source_path(source_path)
        .parse()?;
    Ok(ParseReport {
        program: output.program,
        warnings: output.warnings,
    })
}

/// Parse a source module. `fn main()` is optional; the module's `setup()` is
/// run by the interpreter when the module is imported.
pub fn parse_library(source: &str) -> Result<ParseReport, Diagnostic> {
    let tokens = Lexer::new(source)
        .scan()
        .map_err(|error| Diagnostic::new(error.message, error.line, error.column))?;
    let output = parser::Parser::new(tokens).parse_library()?;
    Ok(ParseReport {
        program: output.program,
        warnings: output.warnings,
    })
}

/// Parse a module with its source path, enabling relative macro imports.
pub fn parse_library_from(
    source: &str,
    source_path: &std::path::Path,
) -> Result<ParseReport, Diagnostic> {
    let tokens = Lexer::new(source)
        .scan()
        .map_err(|error| Diagnostic::new(error.message, error.line, error.column))?;
    let output = parser::Parser::new(tokens)
        .with_source_path(source_path)
        .parse_library()?;
    Ok(ParseReport {
        program: output.program,
        warnings: output.warnings,
    })
}

/// Parse a module and always return the warnings, even when parsing fails.
///
/// CLI tools print parser warnings as they are produced, so a later syntax
/// error must not hide the deprecation and missing-`setup` messages collected
/// before it.
pub fn parse_library_with_warnings(
    source: &str,
    source_path: &std::path::Path,
) -> (Vec<Warning>, Result<ParseReport, Diagnostic>) {
    parse_reporting(source, source_path, false)
}

/// Parse an entry-point program and always return the warnings, even when
/// parsing fails.
pub fn parse_source_with_warnings(
    source: &str,
    source_path: &std::path::Path,
) -> (Vec<Warning>, Result<ParseReport, Diagnostic>) {
    parse_reporting(source, source_path, true)
}

fn parse_reporting(
    source: &str,
    source_path: &std::path::Path,
    require_main: bool,
) -> (Vec<Warning>, Result<ParseReport, Diagnostic>) {
    let tokens = match Lexer::new(source).scan() {
        Ok(tokens) => tokens,
        Err(error) => {
            return (
                Vec::new(),
                Err(Diagnostic::new(error.message, error.line, error.column)),
            )
        }
    };
    let (result, mut warnings) = parser::Parser::new(tokens)
        .with_source_path(source_path)
        .parse_reporting(require_main);
    match result {
        Ok(output) => {
            warnings.extend(output.warnings);
            (
                warnings,
                Ok(ParseReport {
                    program: output.program,
                    warnings: Vec::new(),
                }),
            )
        }
        Err(error) => (warnings, Err(error)),
    }
}

static LAST_OPT_STATS: std::sync::Mutex<Option<optimizer::Stats>> = std::sync::Mutex::new(None);

fn maybe_optimized(program: &ast::Program) -> ast::Program {
    let mut optimized = program.clone();
    let stats = if optimizer_enabled() {
        optimizer::optimize_program(&mut optimized)
    } else {
        optimizer::Stats::default()
    };
    if let Ok(mut slot) = LAST_OPT_STATS.lock() {
        *slot = Some(stats);
    }
    optimized
}

/// Run an already-parsed program, using stdin/stdout like the C++ interpreter.
pub fn execute_program(program: &ast::Program) -> Result<(), Diagnostic> {
    let program = maybe_optimized(program);
    interp::Interpreter::new(&program).run()
}

/// Run a program with the directory its source came from, used to resolve
/// relative imports.
pub fn execute_program_from(
    program: &ast::Program,
    source_directory: &std::path::Path,
) -> Result<(), Diagnostic> {
    let program = maybe_optimized(program);
    interp::Interpreter::new(&program)
        .with_source_directory(source_directory)
        .run()
}

/// Run a program in debug mode (interactive stepping/breakpoints).
pub fn execute_program_debug(
    program: &ast::Program,
    source_directory: &std::path::Path,
    breakpoints: std::collections::BTreeSet<i32>,
) -> Result<(), Diagnostic> {
    execute_program_debug_with_source(program, source_directory, breakpoints, "")
}

/// Run a program in debug mode with source text for listing.
pub fn execute_program_debug_with_source(
    program: &ast::Program,
    source_directory: &std::path::Path,
    breakpoints: std::collections::BTreeSet<i32>,
    source: &str,
) -> Result<(), Diagnostic> {
    let program = maybe_optimized(program);
    let mut interpreter =
        interp::Interpreter::new(&program).with_source_directory(source_directory);
    interpreter.enable_debug(breakpoints);
    interpreter.set_debug_source(source);
    interpreter.run()
}

/// Lex, parse and run a program. Warnings collected by the parser are returned
/// only when the program runs successfully; callers that need them earlier
/// should use [`parse_source`] and [`execute_program`].
pub fn execute_source(source: &str) -> Result<Vec<Warning>, Diagnostic> {
    let report = parse_source(source)?;
    execute_program(&report.program)?;
    Ok(report.warnings)
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LynxerFfiArg {
    pub tag: u32,
    pub i: i64,
    pub f: f64,
    pub s: *const c_char,
    pub data: *const u8,
    pub data_length: i64,
    pub value: *const c_void,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LynxerFfiResult {
    pub tag: u32,
    pub i: i64,
    pub f: f64,
    pub s: *const c_char,
    pub data: *const u8,
    pub data_length: i64,
    pub value: *const c_void,
}

const LYNXER_FFI_ARG_INT: u32 = 0;
const LYNXER_FFI_ARG_FLOAT: u32 = 1;
const LYNXER_FFI_ARG_BOOL: u32 = 2;
const LYNXER_FFI_ARG_STRING: u32 = 3;
const LYNXER_FFI_ARG_UINT64: u32 = 4;
const LYNXER_FFI_ARG_BYTES: u32 = 6;
const LYNXER_FFI_VOID: u32 = 0;
const LYNXER_FFI_INT64: u32 = 1;
const LYNXER_FFI_FLOAT64: u32 = 2;
const LYNXER_FFI_CSTRING: u32 = 3;
const LYNXER_FFI_BYTES: u32 = 4;

static EMBED_ACTIVE: AtomicBool = AtomicBool::new(false);
static EMBED_LOCK: Mutex<()> = Mutex::new(());

thread_local! {
    static EMBED_LAST_ERROR: std::cell::RefCell<CString> =
        std::cell::RefCell::new(CString::new("").expect("static embed error"));
    static EMBED_CSTRING: std::cell::RefCell<CString> =
        std::cell::RefCell::new(CString::new("").expect("static embed cstring"));
    static EMBED_BYTES: std::cell::RefCell<Vec<u8>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn set_embed_error(message: impl Into<String>) {
    let text = message.into();
    let text =
        CString::new(text).unwrap_or_else(|_| CString::new("invalid embedding error").unwrap());
    EMBED_LAST_ERROR.with(|slot| *slot.borrow_mut() = text);
}

fn clear_embed_error() {
    EMBED_LAST_ERROR.with(|slot| *slot.borrow_mut() = CString::new("").unwrap());
}

#[repr(C)]
pub struct LynxerEmbedContext {
    interpreter: *mut interp::Interpreter<'static>,
    program: *mut ast::Program,
}

fn read_u64(data: &[u8], position: &mut usize) -> Option<u64> {
    let end = position.checked_add(8)?;
    let bytes = data.get(*position..end)?;
    let mut value = 0u64;
    for byte in bytes.iter().rev() {
        value = (value << 8) | u64::from(*byte);
    }
    *position = end;
    Some(value)
}

fn read_blob(data: &[u8], position: &mut usize) -> Option<String> {
    let size = read_u64(data, position)? as usize;
    let end = position.checked_add(size)?;
    let bytes = data.get(*position..end)?;
    *position = end;
    String::from_utf8(bytes.to_vec()).ok()
}

fn read_blob_bytes(data: &[u8], position: &mut usize) -> Option<Vec<u8>> {
    let size = read_u64(data, position)? as usize;
    let end = position.checked_add(size)?;
    let bytes = data.get(*position..end)?.to_vec();
    *position = end;
    Some(bytes)
}

#[derive(Clone)]
struct EmbeddedModule {
    name: String,
    source: String,
    library: Vec<u8>,
    asset: Vec<u8>,
}

struct EmbeddedArchive {
    main_path: String,
    main_source: String,
    modules: Vec<EmbeddedModule>,
}

fn read_archive_full(data: &[u8]) -> Option<EmbeddedArchive> {
    let mut position = 0;
    if read_u64(data, &mut position)? != 2 {
        return None;
    }
    let main_path = read_blob(data, &mut position)?;
    let main_source = read_blob(data, &mut position)?;
    let count = read_u64(data, &mut position)? as usize;
    let mut modules = Vec::new();
    for _ in 0..count {
        let name = read_blob(data, &mut position)?;
        let source = read_blob(data, &mut position)?;
        let library = read_blob_bytes(data, &mut position)?;
        let asset = read_blob_bytes(data, &mut position)?;
        modules.push(EmbeddedModule {
            name,
            source,
            library,
            asset,
        });
    }
    (position == data.len()).then_some(EmbeddedArchive {
        main_path,
        main_source,
        modules,
    })
}

#[allow(dead_code)]
fn read_archive(data: &[u8]) -> Option<(String, String)> {
    let archive = read_archive_full(data)?;
    Some((archive.main_path, archive.main_source))
}

fn archive_base_name(name: &str) -> String {
    std::path::Path::new(name)
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| name.to_string())
}

/// Register an archive's modules with the interpreter, mirroring C++
/// `runCompiledPayload`/`lynxer_embed_init`: source files go into the
/// in-memory module registry under their import name and file-name aliases,
/// while native libraries and data assets are materialized in a temporary
/// directory (only those need a real path). Returns that directory when one
/// was created.
fn materialize_archive(archive: &EmbeddedArchive) -> Result<Option<std::path::PathBuf>, String> {
    let needs_directory = archive
        .modules
        .iter()
        .any(|module| !module.library.is_empty() || !module.asset.is_empty());

    let mut directory = None;
    if needs_directory {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.as_nanos())
            .unwrap_or(0);
        let path =
            std::env::temp_dir().join(format!("lynxer-bundle-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).map_err(|error| {
            format!("cannot create a temporary directory for bundled files: {error}")
        })?;
        directory = Some(path);
    }

    let mut sources = std::collections::BTreeMap::new();
    let mut libraries = std::collections::BTreeMap::new();
    let mut assets = std::collections::BTreeMap::new();

    for module in &archive.modules {
        if module.library.is_empty() {
            let bare = archive_base_name(&module.name);
            sources.insert(module.name.clone(), module.source.clone());
            sources.insert(bare.clone(), module.source.clone());
            if let Some(stem) = bare.strip_suffix(".lynx") {
                sources.insert(stem.to_string(), module.source.clone());
            } else {
                sources.insert(format!("{bare}.lynx"), module.source.clone());
            }
            continue;
        }
        let Some(directory) = directory.as_ref() else {
            continue;
        };
        let bare = archive_base_name(&module.name);
        let path = directory.join(&bare);
        std::fs::write(&path, &module.library)
            .map_err(|error| format!("cannot write bundled file '{bare}': {error}"))?;
        libraries.insert(module.name.clone(), path.clone());
        libraries.insert(bare, path);
    }

    for module in &archive.modules {
        if module.asset.is_empty() {
            continue;
        }
        let Some(directory) = directory.as_ref() else {
            continue;
        };
        let bare = archive_base_name(&module.name);
        let path = directory.join(&bare);
        std::fs::write(&path, &module.asset)
            .map_err(|error| format!("cannot write bundled file '{bare}': {error}"))?;
        let path = path.to_string_lossy().into_owned();
        assets.insert(module.name.clone(), path.clone());
        assets.insert(bare, path);
    }

    module::set_embedded_sources(sources);
    module::set_embedded_libraries(libraries);
    builtins::set_bundled_assets(assets);
    Ok(directory)
}

#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn lynxer_embed_init(archive: *const u8, length: i64) -> *mut LynxerEmbedContext {
    clear_embed_error();
    let _guard = match EMBED_LOCK.lock() {
        Ok(guard) => guard,
        Err(_) => {
            set_embed_error("lynxer_embed_init: interpreter lock poisoned");
            return std::ptr::null_mut();
        }
    };
    if archive.is_null() || length <= 0 {
        set_embed_error("lynxer_embed_init: the program archive is empty");
        return std::ptr::null_mut();
    }
    if EMBED_ACTIVE.swap(true, Ordering::SeqCst) {
        set_embed_error("the Lynxer embedding runtime supports one program per process");
        return std::ptr::null_mut();
    }

    let data = unsafe { std::slice::from_raw_parts(archive, length as usize) };
    let Some(program_archive) = read_archive_full(data) else {
        EMBED_ACTIVE.store(false, Ordering::SeqCst);
        set_embed_error("lynxer_embed_init: invalid program archive");
        return std::ptr::null_mut();
    };
    let main_path = program_archive.main_path.clone();
    let main_source = program_archive.main_source.clone();
    let bundle_directory = match materialize_archive(&program_archive) {
        Ok(directory) => directory,
        Err(error) => {
            EMBED_ACTIVE.store(false, Ordering::SeqCst);
            set_embed_error(format!("lynxer_embed_init: {error}"));
            return std::ptr::null_mut();
        }
    };
    let source_path = std::path::Path::new(&main_path);
    let report = match parse_library_from(&main_source, source_path) {
        Ok(report) => report,
        Err(error) => {
            EMBED_ACTIVE.store(false, Ordering::SeqCst);
            set_embed_error(format!("lynxer_embed_init: {}", error.message));
            return std::ptr::null_mut();
        }
    };
    if report.program.exports.is_empty() {
        EMBED_ACTIVE.store(false, Ordering::SeqCst);
        set_embed_error("lynxer_embed_init: the program declares no exports");
        return std::ptr::null_mut();
    }

    let program = Box::new(report.program);
    let source_directory = bundle_directory
        .as_deref()
        .or_else(|| source_path.parent())
        .unwrap_or_else(|| std::path::Path::new("."));
    let program_ptr = Box::into_raw(program);
    let program_ref = unsafe { &mut *program_ptr };
    let interpreter = interp::Interpreter::new(program_ref).with_source_directory(source_directory);
    let mut interpreter = unsafe {
        Box::new(std::mem::transmute::<
            interp::Interpreter<'_>,
            interp::Interpreter<'static>,
        >(interpreter))
    };
    if let Err(error) = interpreter.run_setup_only() {
        EMBED_ACTIVE.store(false, Ordering::SeqCst);
        set_embed_error(format!("lynxer_embed_init: {}", error.message));
        return std::ptr::null_mut();
    }
    let interpreter = Box::into_raw(interpreter);
    Box::into_raw(Box::new(LynxerEmbedContext {
        interpreter,
        program: program_ptr,
    }))
}

fn decode_embed_argument(
    argument: &LynxerFfiArg,
    expected: ast::ExportType,
) -> Result<value::Value, String> {
    match expected {
        ast::ExportType::Int64 => match argument.tag {
            LYNXER_FFI_ARG_INT | LYNXER_FFI_ARG_BOOL => Ok(value::Value::Int(argument.i)),
            LYNXER_FFI_ARG_UINT64 => Ok(value::Value::UInt64(argument.i as u64)),
            _ => Err("expected an integer argument".to_string()),
        },
        ast::ExportType::Float64 => match argument.tag {
            LYNXER_FFI_ARG_FLOAT => Ok(value::Value::Float(argument.f)),
            LYNXER_FFI_ARG_INT | LYNXER_FFI_ARG_UINT64 => {
                Ok(value::Value::Float(argument.i as f64))
            }
            _ => Err("expected a numeric argument".to_string()),
        },
        ast::ExportType::CString => {
            if argument.tag != LYNXER_FFI_ARG_STRING {
                return Err("expected a string argument".to_string());
            }
            if argument.s.is_null() {
                return Ok(value::Value::Str(String::new()));
            }
            let text = unsafe { CStr::from_ptr(argument.s) }
                .to_string_lossy()
                .into_owned();
            Ok(value::Value::Str(text))
        }
        ast::ExportType::Bytes => {
            if argument.tag != LYNXER_FFI_ARG_BYTES {
                return Err("expected a bytes argument".to_string());
            }
            if argument.data_length < 0 || (argument.data.is_null() && argument.data_length != 0) {
                return Err("invalid bytes argument".to_string());
            }
            let bytes = if argument.data_length == 0 {
                Vec::new()
            } else {
                unsafe { std::slice::from_raw_parts(argument.data, argument.data_length as usize) }
                    .to_vec()
            };
            Ok(value::Value::Bytes(std::rc::Rc::new(bytes)))
        }
        ast::ExportType::Void => Err("void is not a valid argument type".to_string()),
    }
}

fn encode_embed_result(
    value: value::Value,
    expected: ast::ExportType,
) -> Result<LynxerFfiResult, String> {
    let mut out = LynxerFfiResult::default();
    match expected {
        ast::ExportType::Int64 => {
            out.tag = LYNXER_FFI_INT64;
            out.i = match value {
                value::Value::Int(value) => value,
                value::Value::UInt64(value) => value as i64,
                value::Value::Bool(value) => i64::from(value),
                _ => return Err("exported function did not return an integer".to_string()),
            };
        }
        ast::ExportType::Float64 => {
            out.tag = LYNXER_FFI_FLOAT64;
            out.f = match value {
                value::Value::Float(value) => value,
                value::Value::Int(value) => value as f64,
                value::Value::UInt64(value) => value as f64,
                _ => return Err("exported function did not return a number".to_string()),
            };
        }
        ast::ExportType::CString => {
            let text = match value {
                value::Value::Str(text) => text,
                value::Value::None => String::new(),
                value => value_to_string(&value),
            };
            let text = CString::new(text)
                .map_err(|_| "exported string result contains an interior NUL".to_string())?;
            EMBED_CSTRING.with(|slot| *slot.borrow_mut() = text);
            EMBED_CSTRING.with(|slot| out.s = slot.borrow().as_ptr());
            out.tag = LYNXER_FFI_CSTRING;
        }
        ast::ExportType::Bytes => {
            let value::Value::Bytes(bytes) = value else {
                return Err("exported function did not return bytes".to_string());
            };
            EMBED_BYTES.with(|slot| *slot.borrow_mut() = bytes.as_ref().clone());
            EMBED_BYTES.with(|slot| {
                let bytes = slot.borrow();
                out.data = if bytes.is_empty() {
                    std::ptr::null()
                } else {
                    bytes.as_ptr()
                };
                out.data_length = bytes.len() as i64;
            });
            out.tag = LYNXER_FFI_BYTES;
        }
        ast::ExportType::Void => out.tag = LYNXER_FFI_VOID,
    }
    Ok(out)
}

fn value_to_string(value: &value::Value) -> String {
    value::value_to_string(value)
}

#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn lynxer_embed_call(
    context: *mut LynxerEmbedContext,
    name: *const c_char,
    args: *const LynxerFfiArg,
    arg_count: i64,
    out: *mut LynxerFfiResult,
) -> c_int {
    clear_embed_error();
    if context.is_null() || name.is_null() || out.is_null() {
        set_embed_error("lynxer_embed_call: null argument");
        return 1;
    }
    if arg_count < 0 || (arg_count > 0 && args.is_null()) {
        set_embed_error("lynxer_embed_call: invalid argument count");
        return 1;
    }
    let _guard = match EMBED_LOCK.lock() {
        Ok(guard) => guard,
        Err(_) => {
            set_embed_error("lynxer_embed_call: interpreter lock poisoned");
            return 1;
        }
    };
    let name = unsafe { CStr::from_ptr(name) }
        .to_string_lossy()
        .into_owned();
    let context = unsafe { &mut *context };
    let program = unsafe { &*context.program };
    let Some(signature) = program.exports.get(&name).cloned() else {
        set_embed_error(format!("no exported function named '{name}'"));
        return 1;
    };
    if arg_count as usize != signature.parameters.len() {
        set_embed_error(format!(
            "argument count does not match the exported signature of '{name}'"
        ));
        return 1;
    }
    let mut values = Vec::new();
    for index in 0..arg_count as usize {
        let argument = unsafe { &*args.add(index) };
        match decode_embed_argument(argument, signature.parameters[index]) {
            Ok(value) => values.push(value),
            Err(error) => {
                set_embed_error(format!("exported call '{name}': {error}"));
                return 1;
            }
        }
    }
    let interpreter = unsafe { &mut *context.interpreter };
    match interpreter.call_exported(&name, values) {
        Ok(value) => match encode_embed_result(value, signature.return_type) {
            Ok(result) => {
                unsafe { *out = result };
                0
            }
            Err(error) => {
                set_embed_error(format!("exported call '{name}': {error}"));
                1
            }
        },
        Err(error) => {
            set_embed_error(error.message);
            1
        }
    }
}

#[no_mangle]
pub extern "C" fn lynxer_embed_last_error() -> *const c_char {
    EMBED_LAST_ERROR.with(|slot| slot.borrow().as_ptr())
}

/// Run a compiled/embedded Lynxer archive (C ABI). Returns 0 on success.
#[no_mangle]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub extern "C" fn lynxer_run_embedded_archive(data: *const u8, len: usize) -> c_int {
    if data.is_null() || len == 0 {
        set_embed_error("lynxer_run_embedded_archive: empty archive");
        return 1;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, len) };
    let Some(archive) = read_archive_full(bytes) else {
        set_embed_error("not a bundled lynxer executable");
        return 1;
    };
    let bundle_directory = match materialize_archive(&archive) {
        Ok(directory) => directory,
        Err(error) => {
            let config = lynxer_config::Config::load_defaults_and_files();
            eprintln!(
                "{}",
                config.format(
                    "error.compile_failed",
                    "lynxer: compile failed: {0}",
                    "{0}",
                    &error.to_string()
                )
            );
            return 1;
        }
    };
    let main_path = std::path::Path::new(&archive.main_path);
    let source_directory = bundle_directory
        .as_deref()
        .or_else(|| main_path.parent())
        .unwrap_or_else(|| std::path::Path::new("."))
        .to_path_buf();
    // A compiled executable reports its own argv (program path + arguments),
    // matching the C++ shell; embedded hosts that never set arguments still get
    // the archived program path.
    let process_args: Vec<String> = std::env::args().collect();
    if process_args.is_empty() {
        interp::set_program_args(vec![archive.main_path.clone()]);
    } else {
        interp::set_program_args(process_args);
    }
    let main_source = &archive.main_source;
    let code = match parse_source_from(main_source, main_path) {
        Ok(report) => match execute_program_from(&report.program, &source_directory) {
            Ok(()) => 0,
            Err(error) => match error.exit_code {
                Some(code) => {
                    clear_exit_request(code);
                    code
                }
                None => {
                    eprintln!("{}", render_error(&archive.main_path, main_source, &error));
                    1
                }
            },
        },
        Err(error) => {
            eprintln!("{}", render_error(&archive.main_path, main_source, &error));
            1
        }
    };
    if let Some(directory) = bundle_directory {
        let _ = std::fs::remove_dir_all(directory);
    }
    code
}

#[no_mangle]
pub extern "C" fn lynxer_embed_reset_error() {
    clear_embed_error();
}

#[derive(Debug)]
pub struct CapturedOutput {
    pub stdout: String,
    pub stderr: String,
    pub warnings: Vec<Warning>,
    pub result: Result<(), Diagnostic>,
}

/// Run source and capture stdout/stderr (Unix fd-level redirect). Useful for embedding/tests.
#[cfg(unix)]
pub fn execute_source_captured(source: &str) -> CapturedOutput {
    execute_source_captured_from(source, std::path::Path::new("."))
}

#[cfg(not(unix))]
pub fn execute_source_captured_with_input(source: &str, input: &str) -> CapturedOutput {
    execute_source_captured_from_with_input(source, std::path::Path::new("."), input)
}
#[cfg(not(unix))]
pub fn execute_source_captured_from(
    source: &str,
    source_directory: &std::path::Path,
) -> CapturedOutput {
    execute_source_captured_from_with_input(source, source_directory, "")
}
#[cfg(not(unix))]
pub fn execute_source_captured_from_with_input(
    _source: &str,
    _source_directory: &std::path::Path,
    _input: &str,
) -> CapturedOutput {
    CapturedOutput {
        stdout: String::new(),
        stderr: String::new(),
        warnings: Vec::new(),
        result: Err(Diagnostic::new(
            "execute_source_captured is not implemented on this platform".to_string(),
            0,
            0,
        )),
    }
}

/// Run source with the given stdin contents and capture stdout/stderr.
#[cfg(unix)]
pub fn execute_source_captured_with_input(source: &str, input: &str) -> CapturedOutput {
    execute_source_captured_from_with_input(source, std::path::Path::new("."), input)
}

#[cfg(unix)]
pub fn execute_source_captured_from(
    source: &str,
    source_directory: &std::path::Path,
) -> CapturedOutput {
    execute_source_captured_from_with_input(source, source_directory, "")
}

/// Run source from `source_directory` with `input` as stdin, capturing output.
#[cfg(unix)]
pub fn execute_source_captured_from_with_input(
    source: &str,
    source_directory: &std::path::Path,
    input: &str,
) -> CapturedOutput {
    use std::io::Read;
    #[cfg(target_family = "unix")]
    use std::os::unix::io::AsRawFd;

    let tmp = std::env::temp_dir();
    let pid = std::process::id();
    let out_path = tmp.join(format!("lynxer-cap-out-{pid}.txt"));
    let err_path = tmp.join(format!("lynxer-cap-err-{pid}.txt"));
    let in_path = tmp.join(format!("lynxer-cap-in-{pid}.txt"));

    let fail = |e: std::io::Error| CapturedOutput {
        stdout: String::new(),
        stderr: String::new(),
        warnings: Vec::new(),
        result: Err(Diagnostic::new(format!("capture failed: {e}"), 0, 0)),
    };

    let out_file = match std::fs::File::create(&out_path) {
        Ok(f) => f,
        Err(e) => return fail(e),
    };
    let err_file = match std::fs::File::create(&err_path) {
        Ok(f) => f,
        Err(e) => return fail(e),
    };
    let input_file = match std::fs::File::create(&in_path) {
        Ok(mut f) => {
            let _ = std::io::Write::write_all(&mut f, input.as_bytes());
            f
        }
        Err(e) => return fail(e),
    };
    let in_open = match std::fs::File::open(&in_path) {
        Ok(f) => f,
        Err(e) => return fail(e),
    };

    let result = unsafe {
        let saved_out = libc::dup(libc::STDOUT_FILENO);
        let saved_err = libc::dup(libc::STDERR_FILENO);
        let saved_in = libc::dup(libc::STDIN_FILENO);
        libc::dup2(out_file.as_raw_fd(), libc::STDOUT_FILENO);
        libc::dup2(err_file.as_raw_fd(), libc::STDERR_FILENO);
        libc::dup2(in_open.as_raw_fd(), libc::STDIN_FILENO);

        let (warnings, res) =
            match parse_source_from(source, &source_directory.join("<captured>.lynx")) {
                Ok(report) => {
                    let warnings = report.warnings.clone();
                    let res = execute_program_from(&report.program, source_directory);
                    (warnings, res)
                }
                Err(err) => (Vec::new(), Err(err)),
            };

        use std::io::Write;
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        libc::fflush(std::ptr::null_mut());
        libc::dup2(saved_out, libc::STDOUT_FILENO);
        libc::dup2(saved_err, libc::STDERR_FILENO);
        libc::dup2(saved_in, libc::STDIN_FILENO);
        libc::close(saved_out);
        libc::close(saved_err);
        libc::close(saved_in);
        (warnings, res)
    };
    drop(out_file);
    drop(err_file);
    drop(input_file);
    drop(in_open);

    let mut out_buf = String::new();
    let mut err_buf = String::new();
    if let Ok(mut f) = std::fs::File::open(&out_path) {
        let _ = f.read_to_string(&mut out_buf);
    }
    if let Ok(mut f) = std::fs::File::open(&err_path) {
        let _ = f.read_to_string(&mut err_buf);
    }
    let _ = std::fs::remove_file(&out_path);
    let _ = std::fs::remove_file(&err_path);
    let _ = std::fs::remove_file(&in_path);
    CapturedOutput {
        stdout: out_buf,
        stderr: err_buf,
        warnings: result.0,
        result: result.1,
    }
}

#[cfg(test)]
mod embedding_tests {
    use super::*;
    use std::sync::Mutex;

    static EXIT_STATE_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    #[cfg(unix)]
    fn captured_input_is_redirected() {
        let _guard = EXIT_STATE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // Use a subprocess-free check via the capture helper; stdout reading is
        // done through the temp file so the libtest harness cannot intercept it.
        let out = execute_source_captured_with_input(
            "fn setup(){}\nfn main(){ println(input()); }\n",
            "hello-input\n",
        );
        assert!(out.result.is_ok(), "err: {:?}", out.result.err());
    }

    #[test]
    fn requested_exit_unwinds_execution_and_clears() {
        let _guard = EXIT_STATE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clear_exit_request(0);
        assert!(pending_exit_code().is_none());
        let report = parse_source("fn setup(){}\nfn main(){ while (true) { println(1); } }\n")
            .expect("parse loop");
        request_exit(7);
        let error = execute_program(&report.program).expect_err("exit should unwind");
        assert_eq!(error.exit_code, Some(7));
        clear_exit_request(7);
        assert!(pending_exit_code().is_none());
    }

    #[test]
    fn embedded_archive_propagates_requested_exit() {
        let _guard = EXIT_STATE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clear_exit_request(0);
        let source = "fn setup(){}\nfn main(){ int x = 1; }\n";
        let mut archive = Vec::new();
        archive.extend_from_slice(&2u64.to_le_bytes());
        archive.extend_from_slice(&(9u64.to_le_bytes()));
        archive.extend_from_slice(b"test.lynx");
        archive.extend_from_slice(&(source.len() as u64).to_le_bytes());
        archive.extend_from_slice(source.as_bytes());
        archive.extend_from_slice(&0u64.to_le_bytes());
        request_exit(7);
        let code = lynxer_run_embedded_archive(archive.as_ptr(), archive.len());
        assert_eq!(code, 7);
        assert!(pending_exit_code().is_none());
    }

    #[test]
    fn native_thread_callback_suppression_matches_cpp() {
        let _guard = EXIT_STATE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clear_exit_request(0);
        request_exit(3);
        enter_native_thread_callback();
        // A callback entered while an exit is already pending does not unwind
        // until the request is marked on the callback's own thread.
        assert_eq!(exit_request_should_unwind(), None);
        mark_exit_requested_on_current_thread();
        assert_eq!(exit_request_should_unwind(), Some(3));
        leave_native_thread_callback();
        assert_eq!(exit_request_should_unwind(), Some(3));
        clear_exit_request(3);
        assert!(pending_exit_code().is_none());
    }

    #[test]
    fn initializes_and_calls_an_exported_function() {
        let _guard = EXIT_STATE_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let source = "fn setup(){}\nexport \"cdecl:int64(int64)\" increment(int value) -> int { return value + 1; }\nfn main(){}\n";
        let mut archive = Vec::new();
        archive.extend_from_slice(&2u64.to_le_bytes());
        archive.extend_from_slice(&(9u64.to_le_bytes()));
        archive.extend_from_slice(b"test.lynx");
        archive.extend_from_slice(&(source.len() as u64).to_le_bytes());
        archive.extend_from_slice(source.as_bytes());
        archive.extend_from_slice(&0u64.to_le_bytes());

        let context = lynxer_embed_init(archive.as_ptr(), archive.len() as i64);
        assert!(!context.is_null(), "error: {}", unsafe {
            CStr::from_ptr(lynxer_embed_last_error()).to_string_lossy()
        });
        let name = CString::new("increment").unwrap();
        let argument = LynxerFfiArg {
            tag: LYNXER_FFI_ARG_INT,
            i: 41,
            ..LynxerFfiArg::default()
        };
        let mut result = LynxerFfiResult::default();
        assert_eq!(
            lynxer_embed_call(context, name.as_ptr(), &argument, 1, &mut result),
            0
        );
        assert_eq!(result.tag, LYNXER_FFI_INT64);
        assert_eq!(result.i, 42);
    }
}
