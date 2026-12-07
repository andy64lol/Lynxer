//! Windows stub for the managed `networking*` built-ins.
//!
//! The reference interpreter keeps these names in its unsupported table on
//! non-POSIX hosts, so calling one reports the same message instead of
//! pretending the socket API exists.

use crate::error::Diagnostic;
use crate::value::Value;

const NETWORKING_NAMES: &[&str] = &[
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

/// Dispatch a managed-networking builtin, returning `None` for other names.
///
/// Every networking name is rejected explicitly so the diagnostic matches the
/// C++ unsupported table rather than falling through to "unknown function".
pub fn call(
    name: &str,
    _args: &[Value],
    line: i32,
    column: i32,
) -> Result<Option<Value>, Diagnostic> {
    if NETWORKING_NAMES.contains(&name) {
        return Err(Diagnostic::new(
            format!("{name}() is not supported in Lynxer yet"),
            line,
            column,
        ));
    }
    Ok(None)
}
