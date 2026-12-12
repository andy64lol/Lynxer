//! In-process calls into the C++ tool implementation through `liblynxer`.
//!
//! The C++ interpreter ships the linter, formatter, language server and
//! debugger inside `liblynxer.so`/`lynxer.dll`, exported as the small C ABI in
//! `lynxer/tool_abi.h`. Loading that library lets `lynxer-rust` reuse those
//! pieces without spawning a separate `lynxer` executable.

use std::ffi::{c_char, c_int, CString};
use std::path::PathBuf;

/// Name of the shared library that exports the C++ tool ABI.
fn library_file_name() -> &'static str {
    if cfg!(windows) {
        "lynxer.dll"
    } else {
        "liblynxer.so"
    }
}

/// Returns the shared library to load, or `None` when no copy is installed.
///
/// `LYNXER_CPP_LIBRARY` overrides the search (a file or a directory). Otherwise
/// the same layouts the C++ binary uses are checked: beside the executable,
/// `<prefix>/lib/lynxer`, and the source tree above a `target/` build
/// directory.
pub fn find_library() -> Option<PathBuf> {
    let name = library_file_name();

    if let Some(value) = std::env::var_os("LYNXER_CPP_LIBRARY") {
        if !value.is_empty() {
            let path = PathBuf::from(value);
            let candidate = if path.is_dir() { path.join(name) } else { path };
            return candidate.is_file().then_some(candidate);
        }
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
        if let Some(directory) = exe.parent() {
            candidates.push(directory.join(name));
            candidates.push(directory.join("..").join("lib").join("lynxer").join(name));
            candidates.push(directory.join("..").join(name));
            candidates.push(directory.join("..").join("..").join("lynxer").join(name));
            candidates.push(
                directory
                    .join("..")
                    .join("..")
                    .join("..")
                    .join("lynxer")
                    .join(name),
            );
        }
    }
    #[cfg(unix)]
    candidates.push(PathBuf::from("/usr/lib/lynxer").join(name));

    candidates.into_iter().find(|candidate| candidate.is_file())
}

/// Runs one tool command through the loaded C++ library.
///
/// `args` are the arguments after the program name (`--lint`, `file.lynx`,
/// ...). Returns `None` when the library or symbol cannot be loaded, so the
/// caller can fall back to spawning a C++ binary or to the Rust
/// implementation. The library is intentionally leaked: the tool may leave
/// C++ static state (config catalogue, interrupt handler) that must stay valid
/// until the process exits, and this path runs once per invocation.
pub fn delegate(args: &[String]) -> Option<i32> {
    if crate::delegation_disabled() || args.is_empty() {
        return None;
    }

    let library_path = find_library()?;
    let exe = std::env::current_exe().ok()?;

    let mut strings: Vec<CString> = Vec::with_capacity(args.len() + 1);
    strings.push(CString::new(exe.to_string_lossy().as_bytes()).ok()?);
    for argument in args {
        strings.push(CString::new(argument.as_bytes()).ok()?);
    }
    let mut pointers: Vec<*const c_char> = strings.iter().map(|value| value.as_ptr()).collect();
    pointers.push(std::ptr::null());

    // On Windows the MinGW-built DLL may depend on runtime DLLs placed next to
    // it (libstdc++/libgcc/libwinpthread). The loader searches the executable
    // directory, not the DLL's directory, so make the DLL's directory visible.
    #[cfg(windows)]
    if let Some(dir) = library_path.parent() {
        if let Some(old) = std::env::var_os("PATH") {
            let mut paths = vec![dir.to_path_buf()];
            paths.extend(std::env::split_paths(&old));
            if let Ok(joined) = std::env::join_paths(paths) {
                std::env::set_var("PATH", joined);
            }
        } else {
            std::env::set_var("PATH", dir);
        }
    }

    // SAFETY: the symbol is resolved from a library that stays loaded for the
    // rest of the process, and every pointer comes from a live `CString`.
    let library = match unsafe { libloading::Library::new(&library_path) } {
        Ok(library) => library,
        Err(error) => {
            if std::env::var_os("LYNXER_RUST_DEBUG_DELEGATE").is_some() {
                eprintln!(
                    "lynxer-rust: could not load C++ tool ABI {}: {error}",
                    library_path.display()
                );
            }
            return None;
        }
    };
    let run: libloading::Symbol<unsafe extern "C" fn(c_int, *const *const c_char) -> c_int> =
        match unsafe { library.get(b"lynxer_run_tool\0") } {
            Ok(symbol) => symbol,
            Err(error) => {
                if std::env::var_os("LYNXER_RUST_DEBUG_DELEGATE").is_some() {
                    eprintln!(
                        "lynxer-rust: C++ tool ABI symbol missing in {}: {error}",
                        library_path.display()
                    );
                }
                return None;
            }
        };

    if std::env::var_os("LYNXER_RUST_DEBUG_DELEGATE").is_some() {
        eprintln!(
            "lynxer-rust: delegating '{}' to the in-process C++ tool ABI at {}",
            args[0],
            library_path.display()
        );
    }

    let code = unsafe { run(strings.len() as c_int, pointers.as_ptr()) };
    std::mem::forget(library);
    Some(code)
}
