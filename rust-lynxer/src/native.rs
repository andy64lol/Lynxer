//! Native module loading through the frozen `lynxer_module_init_v1` ABI.
//!
//! This is the Rust counterpart of the native branch of
//! `ImportStatement::execute` in `lynxer/ast.cpp`. A shared library registers
//! its functions, constants and types through three callbacks, and each call
//! is marshalled by `lynxer_ffi` with the same `cdecl:<ret>(<args>)` signature
//! the C++ interpreter uses.

use core::ffi::c_int;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_char, c_void, CStr};

#[derive(Default)]
struct Registration {
    functions: HashMap<String, (usize, String)>,
    constants: HashMap<String, i64>,
    types: HashMap<String, String>,
    error: String,
}

thread_local! {
    static ACTIVE: RefCell<Option<*mut Registration>> = const { RefCell::new(None) };
    /// The library whose initializer is running, used to resolve symbols.
    static ACTIVE_LIBRARY: RefCell<*const libloading::Library> = const { RefCell::new(std::ptr::null()) };
}

fn valid_name(name: *const c_char) -> bool {
    if name.is_null() {
        return false;
    }
    let text = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    let mut characters = text.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    characters.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

extern "C" fn register_function(
    name: *const c_char,
    symbol: *const c_char,
    signature: *const c_char,
) -> i32 {
    let Some(pointer) = ACTIVE.with(|slot| *slot.borrow()) else {
        return 0;
    };
    let registration = unsafe { &mut *pointer };
    if !valid_name(name) || symbol.is_null() || signature.is_null() {
        return 0;
    }
    let name = unsafe { CStr::from_ptr(name) }
        .to_string_lossy()
        .into_owned();
    if registration.functions.contains_key(&name)
        || registration.constants.contains_key(&name)
        || registration.types.contains_key(&name)
    {
        registration.error = "duplicate native registration".to_string();
        return 0;
    }
    let symbol_name = unsafe { CStr::from_ptr(symbol) }
        .to_string_lossy()
        .into_owned();
    let signature = unsafe { CStr::from_ptr(signature) }
        .to_string_lossy()
        .into_owned();
    let mut bytes = symbol_name.clone().into_bytes();
    bytes.push(0);
    let address = ACTIVE_LIBRARY.with(|slot| {
        let pointer = *slot.borrow();
        if pointer.is_null() {
            return None;
        }
        let library = unsafe { &*pointer };
        let found = unsafe { library.get::<*mut c_void>(&bytes) }.ok()?;
        // `libloading` wraps the platform symbol differently on POSIX and
        // Windows; both expose a raw `*mut c_void` we can pass through the
        // Rust FFI engine.
        let raw = unsafe { found.into_raw() };
        #[cfg(unix)]
        let address = raw.into_raw() as usize;
        #[cfg(windows)]
        let address = raw.as_raw_ptr() as usize;
        Some(address)
    });
    let Some(address) = address else {
        registration.error = "registered symbol not found".to_string();
        return 0;
    };
    registration.functions.insert(name, (address, signature));
    1
}

extern "C" fn register_constant(name: *const c_char, value: i64) -> i32 {
    let Some(pointer) = ACTIVE.with(|slot| *slot.borrow()) else {
        return 0;
    };
    let registration = unsafe { &mut *pointer };
    if !valid_name(name) {
        return 0;
    }
    let name = unsafe { CStr::from_ptr(name) }
        .to_string_lossy()
        .into_owned();
    registration.constants.insert(name, value);
    1
}

extern "C" fn register_type(name: *const c_char, layout: *const c_char) -> i32 {
    let Some(pointer) = ACTIVE.with(|slot| *slot.borrow()) else {
        return 0;
    };
    let registration = unsafe { &mut *pointer };
    if !valid_name(name) || layout.is_null() {
        return 0;
    }
    let name = unsafe { CStr::from_ptr(name) }
        .to_string_lossy()
        .into_owned();
    let layout = unsafe { CStr::from_ptr(layout) }
        .to_string_lossy()
        .into_owned();
    registration.types.insert(name, layout);
    1
}

type RegisterFunction = extern "C" fn(*const c_char, *const c_char, *const c_char) -> i32;
type RegisterConstant = extern "C" fn(*const c_char, i64) -> i32;
type RegisterType = extern "C" fn(*const c_char, *const c_char) -> i32;
type Initializer = unsafe extern "C" fn(RegisterFunction, RegisterConstant, RegisterType) -> i32;
type AttachFunction = unsafe extern "C" fn(*const LynxerHostApi) -> i32;
type AttachFunctionV2 = unsafe extern "C" fn(*const LynxerHostApiV2) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LynxerHostApi {
    pub version: c_int,
    pub context: *mut c_void,
    pub invoke: Option<unsafe extern "C" fn(*mut c_void, *const c_char, c_int, f64) -> c_int>,
    pub interrupted: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
    pub program_args: Option<unsafe extern "C" fn(*mut c_void) -> *const c_char>,
    pub blocking: Option<
        unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn(*mut c_void), *mut c_void) -> c_int,
    >,
    pub request_exit: Option<unsafe extern "C" fn(*mut c_void, i64) -> c_int>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LynxerHostApiV2 {
    pub version: c_int,
    pub context: *mut c_void,
    pub invoke: Option<unsafe extern "C" fn(*mut c_void, *const c_char, c_int, f64) -> c_int>,
    pub interrupted: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
    pub program_args: Option<unsafe extern "C" fn(*mut c_void) -> *const c_char>,
    pub blocking: Option<
        unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn(*mut c_void), *mut c_void) -> c_int,
    >,
    pub request_exit: Option<unsafe extern "C" fn(*mut c_void, i64) -> c_int>,
    pub invoke_threadsafe:
        Option<unsafe extern "C" fn(*mut c_void, *const c_char, c_int, f64) -> c_int>,
}

/// A loaded native module. The library is kept alive for as long as any of its
/// function addresses can be called.
pub struct NativeModule {
    pub library: libloading::Library,
    pub functions: HashMap<String, (usize, String)>,
    pub constants: HashMap<String, i64>,
    pub types: HashMap<String, String>,
}

pub fn load(path: &str) -> Result<NativeModule, String> {
    load_with_host(path, None)
}

fn native_load_candidates(path: &str) -> Vec<String> {
    let mut out = vec![path.to_string()];
    let p = std::path::Path::new(path);
    if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
        let base = p.with_extension("");
        let alts: &[&str] = match ext {
            "so" => &["dll", "dylib"],
            "dll" => &["so", "dylib"],
            "dylib" => &["so", "dll"],
            _ => &[],
        };
        for alt in alts {
            out.push(base.with_extension(alt).to_string_lossy().to_string());
        }
    }
    out
}

/// The system message for the last failed `LoadLibraryExW`, matching the C++
/// `platform::lastLibraryError()` text without Rust's `(os error N)` suffix.
#[cfg(windows)]
fn last_library_error() -> String {
    let error = std::io::Error::last_os_error();
    if error.raw_os_error().unwrap_or(0) == 0 {
        return String::new();
    }
    let mut text = error.to_string();
    if let Some(position) = text.rfind(" (os error ") {
        text.truncate(position);
    }
    text
}

pub fn load_with_host(path: &str, host: Option<&LynxerHostApi>) -> Result<NativeModule, String> {
    unsafe {
        let mut first_error: Option<String> = None;
        let mut library_opt: Option<libloading::Library> = None;
        for candidate in native_load_candidates(path) {
            match libloading::Library::new(&candidate) {
                Ok(lib) => {
                    library_opt = Some(lib);
                    break;
                }
                Err(error) => {
                    let name = std::path::Path::new(path)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or(path);
                    let msg = error.to_string();
                    #[cfg(windows)]
                    let msg = if msg == "LoadLibraryExW failed" {
                        let detail = last_library_error();
                        if detail.is_empty() {
                            msg
                        } else {
                            detail
                        }
                    } else {
                        msg
                    };
                    let msg = if msg.contains("No such file or directory") {
                        format!("{candidate}: cannot open shared object file: No such file or directory")
                    } else if msg.starts_with(name) && !msg.starts_with(path) {
                        format!(
                            "{candidate}: {}",
                            msg[name.len()..].trim_start_matches(": ")
                        )
                    } else {
                        msg
                    };
                    let err = format!("could not load native module '{name}': {msg}");
                    if first_error.is_none() {
                        first_error = Some(err);
                    }
                }
            }
        }
        let library = library_opt.ok_or_else(|| {
            first_error.unwrap_or_else(|| format!("could not load native module '{path}'"))
        })?;
        let initializer: libloading::Symbol<Initializer> =
            library.get(b"lynxer_module_init_v1\0").map_err(|_| {
                "native module lifecycle failure: missing lynxer_module_init_v1 entry point"
                    .to_string()
            })?;

        let mut registration = Registration::default();
        ACTIVE_LIBRARY.with(|slot| *slot.borrow_mut() = &library as *const libloading::Library);
        ACTIVE.with(|slot| *slot.borrow_mut() = Some(&mut registration as *mut Registration));
        let status = initializer(register_function, register_constant, register_type);
        ACTIVE.with(|slot| *slot.borrow_mut() = None);
        ACTIVE_LIBRARY.with(|slot| *slot.borrow_mut() = std::ptr::null());
        if status != 0 || !registration.error.is_empty() {
            let detail = if registration.error.is_empty() {
                "initializer returned non-zero".to_string()
            } else {
                registration.error
            };
            return Err(format!("native module lifecycle failure: {detail}"));
        }
        if let Some(host) = host {
            if let Ok(attach) = library.get::<AttachFunctionV2>(b"lynxer_module_attach_v2\0") {
                let v2 = LynxerHostApiV2 {
                    version: 2,
                    context: host.context,
                    invoke: host.invoke,
                    interrupted: host.interrupted,
                    program_args: host.program_args,
                    blocking: host.blocking,
                    request_exit: host.request_exit,
                    invoke_threadsafe: host.invoke,
                };
                if attach(&v2) != 0 {
                    return Err(
                        "native module lifecycle failure: lynxer_module_attach_v2 failed"
                            .to_string(),
                    );
                }
            } else if let Ok(attach) = library.get::<AttachFunction>(b"lynxer_module_attach_v1\0") {
                if attach(host) != 0 {
                    return Err(
                        "native module lifecycle failure: lynxer_module_attach_v1 failed"
                            .to_string(),
                    );
                }
            }
        }
        Ok(NativeModule {
            library,
            functions: registration.functions,
            constants: registration.constants,
            types: registration.types,
        })
    }
}
