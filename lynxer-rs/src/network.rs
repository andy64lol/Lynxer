//! Managed socket builtins ported from `lynxer/builtins.cpp`.
//!
//! Sockets are raw descriptors behind integer handles, so IPv4, UDP and Unix
//! domain sockets share one registry exactly as they do in the C++ interpreter.

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{LazyLock, Mutex};

use crate::error::Diagnostic;
use crate::value::Value;

// The libc crate does not re-export these on Linux; declare the POSIX entry
// points directly so address rendering matches C++ `inet_ntop`.
extern "C" {
    fn inet_ntop(
        family: libc::c_int,
        source: *const libc::c_void,
        destination: *mut libc::c_char,
        size: libc::socklen_t,
    ) -> *const libc::c_char;
}

const INET_ADDRSTRLEN: usize = 16;
const INET6_ADDRSTRLEN: usize = 46;

struct ManagedSocket {
    descriptor: libc::c_int,
    family: libc::c_int,
}

fn sockets() -> &'static Mutex<HashMap<i64, ManagedSocket>> {
    static REGISTRY: LazyLock<Mutex<HashMap<i64, ManagedSocket>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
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

fn int(value: &Value) -> Option<i64> {
    match value {
        Value::Int(number) => Some(*number),
        Value::UInt64(number) if *number <= i64::MAX as u64 => Some(*number as i64),
        Value::Bool(flag) => Some(if *flag { 1 } else { 0 }),
        _ => None,
    }
}

fn nonnegative_int(value: &Value) -> Option<i64> {
    int(value).filter(|number| *number >= 0)
}

/// C++ `asBool` accepts only a boolean or an integer.
fn as_bool(value: &Value) -> bool {
    match value {
        Value::Bool(flag) => *flag,
        Value::Int(number) => *number != 0,
        _ => false,
    }
}

fn errno_text() -> (i32, String) {
    let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
    let rendered = std::io::Error::from_raw_os_error(code).to_string();
    let text = match rendered.rfind(" (os error ") {
        Some(index) if rendered.ends_with(')') => rendered[..index].to_string(),
        _ => rendered,
    };
    (code, text)
}

fn fail_errno(operation: &str, line: i32, column: i32) -> Diagnostic {
    let (code, text) = errno_text();
    fail(
        format!("{operation}() failed: [{code}] {text}"),
        line,
        column,
    )
}

fn handle_arg(value: &Value, operation: &str, line: i32, column: i32) -> Result<i64, Diagnostic> {
    let handle = int(value).filter(|number| *number >= 0).ok_or_else(|| {
        fail(
            format!("{operation}() expects a socket handle"),
            line,
            column,
        )
    })?;
    if !sockets()
        .lock()
        .expect("socket registry")
        .contains_key(&handle)
    {
        return Err(fail(
            format!("{operation}() received an unknown or closed socket handle"),
            line,
            column,
        ));
    }
    Ok(handle)
}

/// Native descriptor behind a managed socket handle, used by async poll.
pub fn resource_fd(value: &Value) -> Option<libc::c_int> {
    let handle = int(value)?;
    sockets()
        .lock()
        .ok()?
        .get(&handle)
        .map(|socket| socket.descriptor)
}

fn socket_of(handle: i64) -> ManagedSocket {
    let registry = sockets().lock().expect("socket registry");
    let socket = registry.get(&handle).expect("validated socket handle");
    ManagedSocket {
        descriptor: socket.descriptor,
        family: socket.family,
    }
}

/// Build a sockaddr for `bind`/`connect`. A two-argument call with a string is
/// a Unix path; a three-argument call is an IPv4 host and port.
fn socket_address(
    args: &[Value],
    storage: &mut libc::sockaddr_storage,
) -> Result<libc::socklen_t, ()> {
    unsafe {
        if args.len() == 2 {
            let Some(path) = as_str(&args[1]) else {
                return Err(());
            };
            let mut address: libc::sockaddr_un = std::mem::zeroed();
            address.sun_family = libc::AF_UNIX as libc::sa_family_t;
            let bytes = path.as_bytes();
            if bytes.len() >= address.sun_path.len() {
                return Err(());
            }
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr() as *const libc::c_char,
                address.sun_path.as_mut_ptr(),
                bytes.len(),
            );
            address.sun_path[bytes.len()] = 0;
            std::ptr::write(
                storage as *mut libc::sockaddr_storage as *mut libc::sockaddr_un,
                address,
            );
            return Ok(std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t);
        }
        if args.len() == 3 {
            let Some(host) = as_str(&args[1]) else {
                return Err(());
            };
            let Some(port) = nonnegative_int(&args[2]) else {
                return Err(());
            };
            let service = CString::new(port.to_string()).map_err(|_| ())?;
            let host_text = CString::new(host).map_err(|_| ())?;
            let mut hints: libc::addrinfo = std::mem::zeroed();
            hints.ai_family = libc::AF_INET;
            hints.ai_socktype = 0;
            let mut results: *mut libc::addrinfo = std::ptr::null_mut();
            if libc::getaddrinfo(
                if host.is_empty() {
                    std::ptr::null()
                } else {
                    host_text.as_ptr()
                },
                service.as_ptr(),
                &hints,
                &mut results,
            ) != 0
                || results.is_null()
            {
                return Err(());
            }
            let address = (*results).ai_addr;
            let length = (*results).ai_addrlen;
            std::ptr::copy_nonoverlapping(
                address as *const u8,
                storage as *mut libc::sockaddr_storage as *mut u8,
                length as usize,
            );
            libc::freeaddrinfo(results);
            return Ok(length);
        }
    }
    Err(())
}

fn open(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 || as_str(&args[0]).is_none() {
        return Err(fail(
            "networkingOpen(kind) expects tcp, udp, or unix",
            line,
            column,
        ));
    }
    let kind = as_str(&args[0]).unwrap().to_lowercase();
    let (family, socket_type) = match kind.as_str() {
        "tcp" => (libc::AF_INET, libc::SOCK_STREAM),
        "udp" => (libc::AF_INET, libc::SOCK_DGRAM),
        "unix" => (libc::AF_UNIX, libc::SOCK_STREAM),
        _ => {
            return Err(fail(
                "networkingOpen() kind must be tcp, udp, or unix",
                line,
                column,
            ))
        }
    };
    let descriptor = unsafe { libc::socket(family, socket_type, 0) };
    if descriptor < 0 {
        return Err(fail_errno("networkingOpen", line, column));
    }
    let handle = next_handle();
    sockets()
        .lock()
        .expect("socket registry")
        .insert(handle, ManagedSocket { descriptor, family });
    Ok(Value::Int(handle))
}

fn bind_or_connect(
    args: &[Value],
    connect: bool,
    line: i32,
    column: i32,
) -> Result<Value, Diagnostic> {
    let operation = if connect {
        "networkingConnect"
    } else {
        "networkingBind"
    };
    if args.is_empty() {
        return Err(fail(
            format!("{operation}(handle, address, port?) expects a socket handle"),
            line,
            column,
        ));
    }
    let handle = handle_arg(&args[0], operation, line, column)?;
    let socket = socket_of(handle);
    let mut storage: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
    let length = socket_address(args, &mut storage).map_err(|_| {
        fail(
            format!("{operation}(handle, address, port?) expects an address and optional non-negative port"),
            line,
            column,
        )
    })?;
    let result = unsafe {
        if connect {
            libc::connect(
                socket.descriptor,
                &storage as *const libc::sockaddr_storage as *const libc::sockaddr,
                length,
            )
        } else {
            libc::bind(
                socket.descriptor,
                &storage as *const libc::sockaddr_storage as *const libc::sockaddr,
                length,
            )
        }
    };
    if result != 0 {
        return Err(fail_errno(operation, line, column));
    }
    Ok(Value::Int(0))
}

fn listen(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 && args.len() != 2 {
        return Err(fail(
            "networkingListen(handle, backlog?) expects a socket handle and optional integer",
            line,
            column,
        ));
    }
    let backlog = if args.len() == 2 {
        let Some(value) = nonnegative_int(&args[1]) else {
            return Err(fail(
                "networkingListen(handle, backlog?) expects a socket handle and optional integer",
                line,
                column,
            ));
        };
        value as libc::c_int
    } else {
        128
    };
    let handle = handle_arg(&args[0], "networkingListen", line, column)?;
    let socket = socket_of(handle);
    if unsafe { libc::listen(socket.descriptor, backlog) } != 0 {
        return Err(fail_errno("networkingListen", line, column));
    }
    Ok(Value::Int(0))
}

fn accept(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "networkingAccept(handle) expects a socket handle",
            line,
            column,
        ));
    }
    let handle = handle_arg(&args[0], "networkingAccept", line, column)?;
    let socket = socket_of(handle);
    let descriptor = unsafe {
        libc::accept(
            socket.descriptor,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if descriptor < 0 {
        return Err(fail_errno("networkingAccept", line, column));
    }
    let new_handle = next_handle();
    sockets().lock().expect("socket registry").insert(
        new_handle,
        ManagedSocket {
            descriptor,
            family: socket.family,
        },
    );
    Ok(Value::Int(new_handle))
}

fn send(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || as_str(&args[1]).is_none() {
        return Err(fail(
            "networkingSend(handle, data) expects a socket handle and string",
            line,
            column,
        ));
    }
    let handle = handle_arg(&args[0], "networkingSend", line, column)?;
    let socket = socket_of(handle);
    let data = as_str(&args[1]).unwrap().as_bytes();
    let count = unsafe {
        libc::send(
            socket.descriptor,
            data.as_ptr() as *const libc::c_void,
            data.len(),
            0,
        )
    };
    if count < 0 {
        return Err(fail_errno("networkingSend", line, column));
    }
    Ok(Value::Int(count as i64))
}

fn receive(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || nonnegative_int(&args[1]).is_none() {
        return Err(fail(
            "networkingReceive(handle, maxBytes) expects a non-negative byte count",
            line,
            column,
        ));
    }
    let handle = handle_arg(&args[0], "networkingReceive", line, column)?;
    let socket = socket_of(handle);
    let wanted = nonnegative_int(&args[1]).unwrap() as usize;
    let mut bytes = vec![0u8; wanted];
    let count = unsafe {
        libc::recv(
            socket.descriptor,
            bytes.as_mut_ptr() as *mut libc::c_void,
            wanted,
            0,
        )
    };
    if count < 0 {
        return Err(fail_errno("networkingReceive", line, column));
    }
    bytes.truncate(count as usize);
    Ok(Value::Str(String::from_utf8_lossy(&bytes).into_owned()))
}

fn close(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "networkingClose(handle) expects a socket handle",
            line,
            column,
        ));
    }
    let handle = handle_arg(&args[0], "networkingClose", line, column)?;
    let socket = socket_of(handle);
    if unsafe { libc::close(socket.descriptor) } != 0 {
        return Err(fail_errno("networkingClose", line, column));
    }
    sockets().lock().expect("socket registry").remove(&handle);
    Ok(Value::Int(0))
}

fn shutdown(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    const USAGE: &str = "networkingShutdown(handle, how) expects read, write, or both";
    if args.len() != 2 || as_str(&args[1]).is_none() {
        return Err(fail(USAGE, line, column));
    }
    let mode = match as_str(&args[1]).unwrap() {
        "read" => libc::SHUT_RD,
        "write" => libc::SHUT_WR,
        "both" => libc::SHUT_RDWR,
        _ => return Err(fail(USAGE, line, column)),
    };
    let handle = handle_arg(&args[0], "networkingShutdown", line, column)?;
    let socket = socket_of(handle);
    if unsafe { libc::shutdown(socket.descriptor, mode) } != 0 {
        return Err(fail_errno("networkingShutdown", line, column));
    }
    Ok(Value::Int(0))
}

fn blocking(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    const USAGE: &str = "networkingBlocking(handle, enabled) expects a socket handle and boolean";
    if args.len() != 2
        || matches!(
            args[1],
            Value::None | Value::Str(_) | Value::Char(_) | Value::List(_) | Value::Tuple(_)
        )
    {
        return Err(fail(USAGE, line, column));
    }
    let enabled = as_bool(&args[1]);
    let handle = handle_arg(&args[0], "networkingBlocking", line, column)?;
    let socket = socket_of(handle);
    let flags = unsafe { libc::fcntl(socket.descriptor, libc::F_GETFL, 0) };
    if flags < 0 {
        return Err(fail_errno("networkingBlocking", line, column));
    }
    let flags = if enabled {
        flags & !libc::O_NONBLOCK
    } else {
        flags | libc::O_NONBLOCK
    };
    if unsafe { libc::fcntl(socket.descriptor, libc::F_SETFL, flags) } != 0 {
        return Err(fail_errno("networkingBlocking", line, column));
    }
    Ok(Value::Int(0))
}

fn option(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    const USAGE: &str =
        "networkingOption(handle, name, value) expects a socket handle, name, and integer";
    if args.len() != 3
        || as_str(&args[1]).is_none()
        || matches!(args[2], Value::None | Value::Str(_) | Value::Char(_))
    {
        return Err(fail(USAGE, line, column));
    }
    let name = as_str(&args[1]).unwrap();
    let option = match name {
        "reuseAddr" => libc::SO_REUSEADDR,
        "keepAlive" => libc::SO_KEEPALIVE,
        "broadcast" => libc::SO_BROADCAST,
        _ => {
            return Err(fail(
                "networkingOption() supports reuseAddr, keepAlive, and broadcast",
                line,
                column,
            ))
        }
    };
    let handle = handle_arg(&args[0], "networkingOption", line, column)?;
    let socket = socket_of(handle);
    let value = if as_bool(&args[2]) {
        1
    } else {
        int(&args[2]).unwrap_or(0) as libc::c_int
    };
    if unsafe {
        libc::setsockopt(
            socket.descriptor,
            libc::SOL_SOCKET,
            option,
            &value as *const libc::c_int as *const libc::c_void,
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        )
    } != 0
    {
        return Err(fail_errno("networkingOption", line, column));
    }
    Ok(Value::Int(0))
}

fn resolve(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || as_str(&args[0]).is_none() || nonnegative_int(&args[1]).is_none() {
        return Err(fail(
            "networkingResolve(host, port) expects a host and non-negative port",
            line,
            column,
        ));
    }
    let host = CString::new(as_str(&args[0]).unwrap()).map_err(|_| {
        fail(
            "networkingResolve(host, port) expects a host and non-negative port",
            line,
            column,
        )
    })?;
    let service = CString::new(nonnegative_int(&args[1]).unwrap().to_string()).unwrap();
    let mut hints: libc::addrinfo = unsafe { std::mem::zeroed() };
    hints.ai_socktype = libc::SOCK_STREAM;
    let mut results: *mut libc::addrinfo = std::ptr::null_mut();
    let status =
        unsafe { libc::getaddrinfo(host.as_ptr(), service.as_ptr(), &hints, &mut results) };
    if status != 0 {
        let text = unsafe { CStr::from_ptr(libc::gai_strerror(status)) }
            .to_string_lossy()
            .into_owned();
        return Err(fail(
            format!("networkingResolve() failed: [{status}] {text}"),
            line,
            column,
        ));
    }
    let mut addresses = Vec::new();
    let mut entry = results;
    unsafe {
        while !entry.is_null() {
            let address = (*entry).ai_addr;
            let family = (*address).sa_family as libc::c_int;
            let source = if family == libc::AF_INET {
                &(*(address as *const libc::sockaddr_in)).sin_addr as *const _
                    as *const libc::c_void
            } else {
                &(*(address as *const libc::sockaddr_in6)).sin6_addr as *const _
                    as *const libc::c_void
            };
            let mut text = [0u8; INET6_ADDRSTRLEN];
            let converted = inet_ntop(
                family,
                source,
                text.as_mut_ptr() as *mut libc::c_char,
                text.len() as libc::socklen_t,
            );
            if !converted.is_null() {
                let length = text
                    .iter()
                    .position(|byte| *byte == 0)
                    .unwrap_or(text.len());
                addresses.push(String::from_utf8_lossy(&text[..length]).into_owned());
            }
            entry = (*entry).ai_next;
        }
        libc::freeaddrinfo(results);
    }
    addresses.sort();
    addresses.dedup();
    Ok(Value::List(Rc::new(
        addresses.into_iter().map(Value::Str).collect(),
    )))
}

fn address(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "networkingAddress(handle) expects a socket handle",
            line,
            column,
        ));
    }
    let handle = handle_arg(&args[0], "networkingAddress", line, column)?;
    let socket = socket_of(handle);
    let mut storage: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
    let mut length = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
    if unsafe {
        libc::getsockname(
            socket.descriptor,
            &mut storage as *mut libc::sockaddr_storage as *mut libc::sockaddr,
            &mut length,
        )
    } != 0
    {
        return Err(fail_errno("networkingAddress", line, column));
    }
    unsafe {
        if storage.ss_family as libc::c_int == libc::AF_UNIX {
            let unix = &*(&storage as *const libc::sockaddr_storage as *const libc::sockaddr_un);
            let path = CStr::from_ptr(unix.sun_path.as_ptr()).to_string_lossy();
            return Ok(Value::Str(format!("\"{}\"", path)));
        }
        let ipv4 = &*(&storage as *const libc::sockaddr_storage as *const libc::sockaddr_in);
        let mut text = [0u8; INET_ADDRSTRLEN];
        inet_ntop(
            libc::AF_INET,
            &ipv4.sin_addr as *const _ as *const libc::c_void,
            text.as_mut_ptr() as *mut libc::c_char,
            text.len() as libc::socklen_t,
        );
        let length = text
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(text.len());
        let host = String::from_utf8_lossy(&text[..length]);
        let port = u16::from_be(ipv4.sin_port);
        Ok(Value::Str(format!("[\"{host}\",{port}]")))
    }
}

/// Dispatch a managed-networking builtin, returning `None` for other names.
pub fn call(
    name: &str,
    args: &[Value],
    line: i32,
    column: i32,
) -> Result<Option<Value>, Diagnostic> {
    let value = match name {
        "networkingOpen" => open(args, line, column)?,
        "networkingBind" => bind_or_connect(args, false, line, column)?,
        "networkingConnect" => bind_or_connect(args, true, line, column)?,
        "networkingListen" => listen(args, line, column)?,
        "networkingAccept" => accept(args, line, column)?,
        "networkingSend" => send(args, line, column)?,
        "networkingReceive" => receive(args, line, column)?,
        "networkingClose" => close(args, line, column)?,
        "networkingShutdown" => shutdown(args, line, column)?,
        "networkingBlocking" => blocking(args, line, column)?,
        "networkingOption" => option(args, line, column)?,
        "networkingResolve" => resolve(args, line, column)?,
        "networkingAddress" => address(args, line, column)?,
        _ => return Ok(None),
    };
    Ok(Some(value))
}
