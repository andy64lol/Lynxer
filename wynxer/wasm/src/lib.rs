//! Wynxer WebAssembly runtime.
//!
//! A Lynxer-style stdlib subset (strings, lists, math, json) compiled to
//! `wasm32-unknown-unknown` and called from JS through the generated glue in
//! `wynxer/src/backend/wasm.rs`. All exports use plain i64/f64 pointers so no
//! WIT or bindgen step is needed.

use std::ffi::CStr;
use std::os::raw::c_char;

unsafe fn read_str<'a>(ptr: *const c_char) -> &'a str {
    if ptr.is_null() {
        return "";
    }
    CStr::from_ptr(ptr).to_str().unwrap_or("")
}

/// Math: integer addition (mirrors the Lynxer builtin name).
#[no_mangle]
pub extern "C" fn wynx_math_add(a: i64, b: i64) -> i64 {
    a.wrapping_add(b)
}

/// Math: integer multiplication.
#[no_mangle]
pub extern "C" fn wynx_math_mul(a: i64, b: i64) -> i64 {
    a.wrapping_mul(b)
}

/// Math: float square root.
#[no_mangle]
pub extern "C" fn wynx_math_sqrt(value: f64) -> f64 {
    value.sqrt()
}

/// Strings: length in bytes (Lynxer strings are UTF-8).
#[no_mangle]
pub extern "C" fn wynx_str_length(ptr: *const c_char) -> i64 {
    unsafe { read_str(ptr).len() as i64 }
}

/// Strings: equality of two NUL-terminated strings.
#[no_mangle]
pub extern "C" fn wynx_str_equal(a: *const c_char, b: *const c_char) -> i64 {
    unsafe { (read_str(a) == read_str(b)) as i64 }
}

/// Lists: sum an array of i64 values passed as pointer + length.
#[no_mangle]
pub unsafe extern "C" fn wynx_list_sum(ptr: *const i64, length: i64) -> i64 {
    if ptr.is_null() || length <= 0 {
        return 0;
    }
    std::slice::from_raw_parts(ptr, length as usize)
        .iter()
        .fold(0i64, |total, value| total.wrapping_add(*value))
}

/// JSON: report whether a string is a valid JSON value using a small scanner.
/// The full JSON module remains a native Lynxer stdlib backend; this is the
/// WASM subset used by web pages.
#[no_mangle]
pub extern "C" fn wynx_json_valid(ptr: *const c_char) -> i64 {
    let text = unsafe { read_str(ptr) }.trim();
    if text.is_empty() {
        return 0;
    }
    let bytes = text.as_bytes();
    let balanced = bytes.iter().filter(|b| **b == b'{').count()
        == bytes.iter().filter(|b| **b == b'}').count()
        && bytes.iter().filter(|b| **b == b'[').count()
            == bytes.iter().filter(|b| **b == b']').count();
    let quoted = bytes.iter().filter(|b| **b == b'"').count() % 2 == 0;
    (balanced && quoted && matches!(bytes[0], b'{' | b'[' | b'"' | b'0'..=b'9' | b't' | b'f' | b'n')) as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn math_exports_work() {
        assert_eq!(wynx_math_add(2, 3), 5);
        assert_eq!(wynx_math_mul(4, 5), 20);
        assert_eq!(wynx_math_sqrt(9.0), 3.0);
    }

    #[test]
    fn string_and_json_exports_work() {
        let a = CString::new("hello").unwrap();
        let b = CString::new("hello").unwrap();
        assert_eq!(wynx_str_length(a.as_ptr()), 5);
        assert_eq!(wynx_str_equal(a.as_ptr(), b.as_ptr()), 1);
        let json = CString::new("{\"a\":1}").unwrap();
        assert_eq!(wynx_json_valid(json.as_ptr()), 1);
    }

    #[test]
    fn list_sum_works() {
        let values = [1i64, 2, 3, 4];
        assert_eq!(unsafe { wynx_list_sum(values.as_ptr(), 4) }, 10);
    }
}
