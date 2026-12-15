//! Dynamic-library and native-call builtins ported from `lynxer/builtins.cpp`.
//!
//! The native call itself goes through the same `lynxer_ffi_call` engine the
//! C++ front end uses. Library and callback registries are thread-local: a
//! callback holds a Lynxer function value, which is not `Send`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_void, CStr, CString};
use std::os::raw::c_char;
use std::rc::Rc;

use lynxer_ffi::{lynxer_ffi_call, lynxer_ffi_last_error, LynxerFfiArg, LynxerFfiResult};

use crate::error::Diagnostic;
use crate::value::Value;

use dynlib::{
    last_dynamic_library_error, load_dynamic_library, lookup_symbol, unload_dynamic_library,
};

#[repr(C)]
#[derive(Clone, Copy)]
struct FfiValueField {
    name: *const u8,
    name_length: i64,
    r#type: *const u8,
    type_length: i64,
    constant: u32,
    value: *const FfiValue,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct FfiEnum {
    enum_name: *const u8,
    enum_name_length: i64,
    variant_name: *const u8,
    variant_name_length: i64,
    fields: *const FfiValueField,
    count: i64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct FfiBytes {
    data: *const u8,
    length: i64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct FfiArray {
    items: *const FfiValue,
    count: i64,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct FfiRecord {
    fields: *const FfiValueField,
    count: i64,
    type_name: *const u8,
    type_name_length: i64,
    display_name: *const u8,
    display_name_length: i64,
    kind: u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
union FfiValueUnion {
    i: i64,
    u: u64,
    f: f64,
    boolean: u32,
    bytes: FfiBytes, // also used for string/char
    array: FfiArray,
    record: FfiRecord,
    enumeration: FfiEnum,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct FfiValue {
    tag: u32,
    value: FfiValueUnion,
}

struct FfiValueArena {
    // Values are boxed so pointers returned by `value_ptr` remain stable.
    #[allow(clippy::vec_box)]
    values: Vec<Box<FfiValue>>,
    strings: Vec<Box<[u8]>>,
    arrays: Vec<Box<[FfiValue]>>,
    field_arrays: Vec<Box<[FfiValueField]>>,
}

impl FfiValueArena {
    fn new() -> Self {
        Self {
            values: Vec::new(),
            strings: Vec::new(),
            arrays: Vec::new(),
            field_arrays: Vec::new(),
        }
    }
    fn bytes(&mut self, s: &[u8]) -> (*const u8, i64) {
        let b = s.to_vec().into_boxed_slice();
        let ptr = b.as_ptr();
        let len = b.len() as i64;
        self.strings.push(b);
        (ptr, len)
    }
    fn str_bytes(&mut self, s: &str) -> (*const u8, i64) {
        self.bytes(s.as_bytes())
    }
    fn value_ptr(&mut self, v: FfiValue) -> *const FfiValue {
        let b = Box::new(v);
        let p: *const FfiValue = &*b;
        self.values.push(b);
        p
    }
}

struct Callback {
    #[allow(dead_code)]
    signature: String,
    function: Value,
}

thread_local! {
    static LIBRARIES: RefCell<HashMap<usize, *mut c_void>> = RefCell::new(HashMap::new());
    static SYMBOLS: RefCell<HashMap<usize, usize>> = RefCell::new(HashMap::new());
    static CALLBACKS: RefCell<HashMap<i64, Callback>> = RefCell::new(HashMap::new());
}

/// Mark a registry key as open. Native-module handles use their own integer
/// key so `ffiCall` can reject addresses whose owner has been closed.
pub fn register_library(key: usize) {
    LIBRARIES.with(|libraries| libraries.borrow_mut().insert(key, key as *mut c_void));
}

/// Associate a native address with its owning library key.
pub fn register_symbol(address: usize, owner: usize) {
    SYMBOLS.with(|symbols| symbols.borrow_mut().insert(address, owner));
}

/// Drop a registry key when its native module closes.
pub fn unregister_library(key: usize) {
    LIBRARIES.with(|libraries| libraries.borrow_mut().remove(&key));
}

fn fail(message: impl Into<String>, line: i32, column: i32) -> Diagnostic {
    Diagnostic::new(message, line, column)
}

fn build_ffi_value(value: &Value, arena: &mut FfiValueArena) -> *const FfiValue {
    let zero = FfiValueUnion { i: 0 };
    match value {
        Value::None
        | Value::Sentinel(_)
        | Value::Object(_)
        | Value::Function(_)
        | Value::Codeblock(_)
        | Value::Module(_) => arena.value_ptr(FfiValue {
            tag: 0,
            value: zero,
        }),
        Value::Int(n) => arena.value_ptr(FfiValue {
            tag: 1,
            value: FfiValueUnion { i: *n },
        }),
        Value::Float(n) => arena.value_ptr(FfiValue {
            tag: 2,
            value: FfiValueUnion { f: *n },
        }),
        Value::Bool(b) => arena.value_ptr(FfiValue {
            tag: 3,
            value: FfiValueUnion {
                boolean: if *b { 1 } else { 0 },
            },
        }),
        Value::Str(s) => {
            let (data, length) = arena.str_bytes(s);
            arena.value_ptr(FfiValue {
                tag: 4,
                value: FfiValueUnion {
                    bytes: FfiBytes { data, length },
                },
            })
        }
        Value::Char(s) => {
            let (data, length) = arena.str_bytes(s);
            arena.value_ptr(FfiValue {
                tag: 10,
                value: FfiValueUnion {
                    bytes: FfiBytes { data, length },
                },
            })
        }
        Value::Bytes(bytes) => {
            let (data, length) = arena.bytes(bytes);
            arena.value_ptr(FfiValue {
                tag: 5,
                value: FfiValueUnion {
                    bytes: FfiBytes { data, length },
                },
            })
        }
        Value::UInt64(n) => arena.value_ptr(FfiValue {
            tag: 9,
            value: FfiValueUnion { u: *n },
        }),
        Value::List(items) => {
            let mut vals: Vec<FfiValue> = Vec::with_capacity(items.len());
            for item in items.iter() {
                vals.push(unsafe { *build_ffi_value(item, arena) });
            }
            let boxed = vals.into_boxed_slice();
            let items_ptr = boxed.as_ptr();
            let count = boxed.len() as i64;
            arena.arrays.push(boxed);
            arena.value_ptr(FfiValue {
                tag: 6,
                value: FfiValueUnion {
                    array: FfiArray {
                        items: items_ptr,
                        count,
                    },
                },
            })
        }
        Value::Tuple(items) => {
            let mut vals: Vec<FfiValue> = Vec::with_capacity(items.len());
            for item in items.iter() {
                vals.push(unsafe { *build_ffi_value(item, arena) });
            }
            let boxed = vals.into_boxed_slice();
            let items_ptr = boxed.as_ptr();
            let count = boxed.len() as i64;
            arena.arrays.push(boxed);
            arena.value_ptr(FfiValue {
                tag: 8,
                value: FfiValueUnion {
                    array: FfiArray {
                        items: items_ptr,
                        count,
                    },
                },
            })
        }
        Value::Struct(s) => {
            let borrowed = s.fields.borrow();
            let mut fields: Vec<FfiValueField> = Vec::with_capacity(borrowed.len());
            for (name, field) in borrowed.iter() {
                let (name_ptr, name_len) = arena.str_bytes(name);
                let (type_ptr, type_len) = arena.str_bytes(&field.type_name);
                let value_ptr = build_ffi_value(&field.value, arena);
                fields.push(FfiValueField {
                    name: name_ptr,
                    name_length: name_len,
                    r#type: type_ptr,
                    type_length: type_len,
                    constant: if field.constant { 1 } else { 0 },
                    value: value_ptr,
                });
            }
            let boxed = fields.into_boxed_slice();
            let fields_ptr = boxed.as_ptr();
            let count = boxed.len() as i64;
            arena.field_arrays.push(boxed);
            let (type_name, type_name_length) = arena.str_bytes(&s.type_name);
            let (display_name, display_name_length) = arena.str_bytes(&s.type_name);
            arena.value_ptr(FfiValue {
                tag: 7,
                value: FfiValueUnion {
                    record: FfiRecord {
                        fields: fields_ptr,
                        count,
                        type_name,
                        type_name_length,
                        display_name,
                        display_name_length,
                        kind: 1,
                    },
                },
            })
        }
        Value::Vargroup(fields_map) => {
            let borrowed = fields_map.borrow();
            let mut fields: Vec<FfiValueField> = Vec::with_capacity(borrowed.len());
            for (name, field) in borrowed.iter() {
                let (name_ptr, name_len) = arena.str_bytes(name);
                let (type_ptr, type_len) = arena.str_bytes(&field.type_name);
                let value_ptr = build_ffi_value(&field.value, arena);
                fields.push(FfiValueField {
                    name: name_ptr,
                    name_length: name_len,
                    r#type: type_ptr,
                    type_length: type_len,
                    constant: if field.constant { 1 } else { 0 },
                    value: value_ptr,
                });
            }
            let boxed = fields.into_boxed_slice();
            let fields_ptr = boxed.as_ptr();
            let count = boxed.len() as i64;
            arena.field_arrays.push(boxed);
            let (type_name, type_name_length) = arena.str_bytes("vargroup");
            let (display_name, display_name_length) = arena.str_bytes("vargroup");
            arena.value_ptr(FfiValue {
                tag: 7,
                value: FfiValueUnion {
                    record: FfiRecord {
                        fields: fields_ptr,
                        count,
                        type_name,
                        type_name_length,
                        display_name,
                        display_name_length,
                        kind: 0,
                    },
                },
            })
        }
        Value::Enum(e) => {
            let mut fields: Vec<FfiValueField> = Vec::with_capacity(e.fields.len());
            for (name, val) in e.fields.iter() {
                let (name_ptr, name_len) = arena.str_bytes(name);
                let (type_ptr, type_len) = arena.str_bytes(&val.type_name_owned());
                let value_ptr = build_ffi_value(val, arena);
                fields.push(FfiValueField {
                    name: name_ptr,
                    name_length: name_len,
                    r#type: type_ptr,
                    type_length: type_len,
                    constant: 0,
                    value: value_ptr,
                });
            }
            let boxed = fields.into_boxed_slice();
            let fields_ptr = boxed.as_ptr();
            let count = boxed.len() as i64;
            arena.field_arrays.push(boxed);
            let (enum_name, enum_name_length) = arena.str_bytes(&e.enum_name);
            let (variant_name, variant_name_length) = arena.str_bytes(&e.variant_name);
            arena.value_ptr(FfiValue {
                tag: 11,
                value: FfiValueUnion {
                    enumeration: FfiEnum {
                        enum_name,
                        enum_name_length,
                        variant_name,
                        variant_name_length,
                        fields: fields_ptr,
                        count,
                    },
                },
            })
        }
    }
}

unsafe fn decode_bytes(data: *const u8, length: i64) -> Vec<u8> {
    if length <= 0 || data.is_null() {
        return Vec::new();
    }
    std::slice::from_raw_parts(data, length as usize).to_vec()
}
unsafe fn decode_cstr(ptr: *const u8, len: i64) -> String {
    if ptr.is_null() || len < 0 {
        return String::new();
    }
    String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len as usize)).into_owned()
}
unsafe fn decode_ffi_value(ptr: *const FfiValue) -> Value {
    if ptr.is_null() {
        return Value::None;
    }
    let v = &*ptr;
    match v.tag {
        0 => Value::None,
        1 => Value::Int(v.value.i),
        2 => Value::Float(v.value.f),
        3 => Value::Bool(v.value.boolean != 0),
        4 => Value::Str(
            String::from_utf8_lossy(&decode_bytes(v.value.bytes.data, v.value.bytes.length))
                .into_owned(),
        ),
        5 => Value::Bytes(Rc::new(decode_bytes(
            v.value.bytes.data,
            v.value.bytes.length,
        ))),
        6 => {
            let arr = v.value.array;
            let mut items = Vec::new();
            if !arr.items.is_null() && arr.count > 0 {
                for i in 0..arr.count as usize {
                    let item_ptr = arr.items.add(i);
                    items.push(decode_ffi_value(item_ptr));
                }
            }
            Value::List(Rc::new(items))
        }
        7 => {
            let rec = v.value.record;
            let mut fields = Vec::new();
            if !rec.fields.is_null() && rec.count > 0 {
                for i in 0..rec.count as usize {
                    let f = &*rec.fields.add(i);
                    let name = decode_cstr(f.name, f.name_length);
                    let type_name = decode_cstr(f.r#type, f.type_length);
                    let val = decode_ffi_value(f.value);
                    fields.push((
                        name,
                        crate::value::VargroupFieldValue {
                            type_name,
                            value: val,
                            constant: f.constant != 0,
                        },
                    ));
                }
            }
            if rec.kind == 1 {
                let type_name = decode_cstr(rec.type_name, rec.type_name_length);
                Value::Struct(Rc::new(crate::value::StructValue {
                    type_name,
                    fields: Rc::new(std::cell::RefCell::new(fields)),
                }))
            } else {
                Value::Vargroup(Rc::new(std::cell::RefCell::new(
                    fields.into_iter().collect(),
                )))
            }
        }
        8 => {
            let arr = v.value.array;
            let mut items = Vec::new();
            if !arr.items.is_null() && arr.count > 0 {
                for i in 0..arr.count as usize {
                    let item_ptr = arr.items.add(i);
                    items.push(decode_ffi_value(item_ptr));
                }
            }
            Value::Tuple(Rc::new(items))
        }
        9 => Value::UInt64(v.value.u),
        10 => Value::Char(
            String::from_utf8_lossy(&decode_bytes(v.value.bytes.data, v.value.bytes.length))
                .into_owned(),
        ),
        11 => {
            let e = v.value.enumeration;
            let enum_name = decode_cstr(e.enum_name, e.enum_name_length);
            let variant_name = decode_cstr(e.variant_name, e.variant_name_length);
            let mut fields = Vec::new();
            if !e.fields.is_null() && e.count > 0 {
                for i in 0..e.count as usize {
                    let f = &*e.fields.add(i);
                    let name = decode_cstr(f.name, f.name_length);
                    let val = decode_ffi_value(f.value);
                    fields.push((name, val));
                }
            }
            Value::Enum(std::rc::Rc::new(crate::value::EnumValue {
                enum_name,
                variant_name,
                fields,
            }))
        }
        _ => Value::None,
    }
}

fn as_str(value: &Value) -> Option<&str> {
    match value {
        Value::Str(text) | Value::Char(text) => Some(text),
        _ => None,
    }
}

fn as_list(value: &Value) -> Option<&Rc<Vec<Value>>> {
    if let Value::List(items) = value {
        Some(items)
    } else {
        None
    }
}

fn address(value: &Value, operation: &str, line: i32, column: i32) -> Result<usize, Diagnostic> {
    match value {
        Value::Int(number) if *number != 0 => Ok(*number as usize),
        Value::UInt64(number) if *number != 0 => Ok(*number as usize),
        _ => Err(fail(
            format!("{operation}() expects a non-zero native address"),
            line,
            column,
        )),
    }
}

fn load_library(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 || as_str(&args[0]).is_none() {
        return Err(fail(
            "ffiLoadLibrary(path) expects a library path",
            line,
            column,
        ));
    }
    let path = CString::new(as_str(&args[0]).unwrap())
        .map_err(|_| fail("ffiLoadLibrary(path) expects a library path", line, column))?;
    let handle = unsafe { load_dynamic_library(&path) };
    if handle.is_null() {
        let reason = last_dynamic_library_error();
        return Err(fail(
            format!(
                "ffiLoadLibrary() failed: {}",
                if reason.is_empty() {
                    "unknown error"
                } else {
                    &reason
                }
            ),
            line,
            column,
        ));
    }
    let address = handle as usize;
    LIBRARIES.with(|libraries| libraries.borrow_mut().insert(address, handle));
    Ok(Value::Int(address as i64))
}

fn lookup(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || as_str(&args[1]).is_none() {
        return Err(fail(
            "ffiLookup(library, symbol) expects a library handle and symbol",
            line,
            column,
        ));
    }
    let library = address(&args[0], "ffiLookup", line, column)?;
    let known = LIBRARIES.with(|libraries| libraries.borrow().contains_key(&library));
    if !known {
        return Err(fail(
            "ffiLookup() received an unknown library handle",
            line,
            column,
        ));
    }
    let symbol = CString::new(as_str(&args[1]).unwrap()).map_err(|_| {
        fail(
            "ffiLookup(library, symbol) expects a library handle and symbol",
            line,
            column,
        )
    })?;
    let pointer = unsafe { lookup_symbol(library as *mut c_void, symbol.as_ptr()) };
    if pointer.is_null() {
        let reason = last_dynamic_library_error();
        return Err(fail(
            format!(
                "ffiLookup() failed: {}",
                if reason.is_empty() {
                    "symbol not found"
                } else {
                    &reason
                }
            ),
            line,
            column,
        ));
    }
    SYMBOLS.with(|symbols| symbols.borrow_mut().insert(pointer as usize, library));
    Ok(Value::Int(pointer as i64))
}

fn close_library(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "ffiCloseLibrary(library) expects a library handle",
            line,
            column,
        ));
    }
    let library = address(&args[0], "ffiCloseLibrary", line, column)?;
    let handle = LIBRARIES.with(|libraries| libraries.borrow_mut().remove(&library));
    let Some(handle) = handle else {
        return Err(fail(
            "ffiCloseLibrary() received an unknown library handle",
            line,
            column,
        ));
    };
    unsafe { unload_dynamic_library(handle) };
    Ok(Value::Int(0))
}

fn make_callback(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || as_str(&args[0]).is_none() {
        return Err(fail(
            "ffiCallback(signature, function) expects a signature and Lynxer function",
            line,
            column,
        ));
    }
    if !matches!(args[1], Value::Function(_)) {
        return Err(fail("ffiCallback() expects a function", line, column));
    }
    let handle = CALLBACKS.with(|callbacks| {
        let mut callbacks = callbacks.borrow_mut();
        let handle = -1 - callbacks.len() as i64;
        callbacks.insert(
            handle,
            Callback {
                signature: as_str(&args[0]).unwrap().to_string(),
                function: args[1].clone(),
            },
        );
        handle
    });
    Ok(Value::Int(handle))
}

fn free_callback(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 {
        return Err(fail(
            "ffiFreeCallback(callback) expects a function address",
            line,
            column,
        ));
    }
    let removed = match &args[0] {
        Value::Int(handle) => CALLBACKS.with(|callbacks| callbacks.borrow_mut().remove(handle)),
        _ => None,
    };
    if removed.is_none() {
        return Err(fail(
            "ffiFreeCallback() received an unknown callback",
            line,
            column,
        ));
    }
    Ok(Value::Int(0))
}

/// Look up a callback handle. `ffiCall` on one invokes the stored Lynxer
/// function directly; the interpreter performs that invocation.
pub fn callback(handle: i64) -> Option<Value> {
    CALLBACKS.with(|callbacks| {
        callbacks
            .borrow()
            .get(&handle)
            .map(|callback| callback.function.clone())
    })
}

/// Invoke a native function through the shared `lynxer_ffi_call` engine.
pub fn call_native(
    address: usize,
    signature: &str,
    arguments: &[Value],
    line: i32,
    column: i32,
) -> Result<Value, Diagnostic> {
    let signature = CString::new(signature)
        .map_err(|_| Diagnostic::new("invalid native function signature", line, column))?;
    let text_storage: Vec<CString> = arguments
        .iter()
        .filter_map(|value| match value {
            Value::Str(text) | Value::Char(text) => CString::new(text.as_str()).ok(),
            _ => None,
        })
        .collect();
    let mut text_index = 0usize;
    let bytes_storage: Vec<std::rc::Rc<Vec<u8>>> = arguments
        .iter()
        .filter_map(|value| match value {
            Value::Bytes(bytes) => Some(bytes.clone()),
            _ => None,
        })
        .collect();
    let mut bytes_index = 0usize;
    let mut value_arena = FfiValueArena::new();
    let mut value_ptrs: Vec<*const FfiValue> = Vec::with_capacity(arguments.len());
    // Pre-build value args so arena owns them for the call duration.
    for value in arguments {
        if matches!(
            value,
            Value::List(_)
                | Value::Tuple(_)
                | Value::Struct(_)
                | Value::Vargroup(_)
                | Value::Enum(_)
                | Value::None
                | Value::Sentinel(_)
                | Value::Object(_)
                | Value::Function(_)
                | Value::Codeblock(_)
                | Value::Module(_)
        ) {
            value_ptrs.push(build_ffi_value(value, &mut value_arena));
        } else {
            value_ptrs.push(std::ptr::null());
        }
    }
    let mut packed: Vec<LynxerFfiArg> = Vec::with_capacity(arguments.len());
    for (idx, value) in arguments.iter().enumerate() {
        let mut argument = LynxerFfiArg {
            tag: 5,
            i: 0,
            f: 0.0,
            s: std::ptr::null(),
            data: std::ptr::null(),
            data_length: 0,
            value: std::ptr::null(),
        };
        let wants_value = signature_param_is_value(signature.to_str().unwrap_or(""), idx);
        if wants_value {
            argument.tag = 7; // ARG_VALUE
            argument.value = build_ffi_value(value, &mut value_arena) as _;
            // Keep storage indices aligned for values that were pre-collected.
            match value {
                Value::Str(_) | Value::Char(_) => {
                    text_index += 1;
                }
                Value::Bytes(_) => {
                    bytes_index += 1;
                }
                _ => {}
            }
            packed.push(argument);
            continue;
        }
        match value {
            Value::Int(number) => {
                argument.tag = 0;
                argument.i = *number;
            }
            Value::UInt64(number) => {
                argument.tag = 4;
                argument.i = *number as i64;
            }
            Value::Float(number) => {
                argument.tag = 1;
                argument.f = *number;
            }
            Value::Bool(flag) => {
                argument.tag = 2;
                argument.i = if *flag { 1 } else { 0 };
                argument.f = if *flag { 1.0 } else { 0.0 };
            }
            Value::Str(_) | Value::Char(_) => {
                argument.tag = 3;
                argument.s = text_storage[text_index].as_ptr();
                text_index += 1;
            }
            Value::Bytes(_) => {
                let bytes = &bytes_storage[bytes_index];
                argument.tag = 6;
                argument.data = bytes.as_ptr();
                argument.data_length = bytes.len() as i64;
                bytes_index += 1;
            }
            _ => {
                argument.tag = 7; // ARG_VALUE
                argument.value = value_ptrs[idx] as _;
            }
        }
        packed.push(argument);
    }
    let mut result = LynxerFfiResult {
        tag: 0,
        i: 0,
        f: 0.0,
        s: std::ptr::null(),
        data: std::ptr::null(),
        data_length: 0,
        value: std::ptr::null(),
    };
    let status = unsafe {
        lynxer_ffi_call(
            address as *mut c_void,
            signature.as_ptr(),
            if packed.is_empty() {
                std::ptr::null()
            } else {
                packed.as_ptr()
            },
            packed.len() as i64,
            &mut result,
        )
    };
    if status != 0 {
        let message = unsafe { CStr::from_ptr(lynxer_ffi_last_error()) }
            .to_string_lossy()
            .into_owned();
        return Err(Diagnostic::new(message, line, column));
    }
    Ok(match result.tag {
        1 => Value::Int(result.i),
        2 => Value::Float(result.f),
        3 if !result.s.is_null() => Value::Str(
            unsafe { CStr::from_ptr(result.s) }
                .to_string_lossy()
                .into_owned(),
        ),
        4 if result.data_length >= 0 => {
            let bytes = if result.data_length == 0 || result.data.is_null() {
                Vec::new()
            } else {
                unsafe { std::slice::from_raw_parts(result.data, result.data_length as usize) }
                    .to_vec()
            };
            Value::Bytes(std::rc::Rc::new(bytes))
        }
        5 if !result.value.is_null() => unsafe {
            decode_ffi_value(result.value as *const FfiValue)
        },
        _ => Value::None,
    })
}

fn signature_param_is_value(signature: &str, index: usize) -> bool {
    // Very small parser: take params inside (...) before -> or end.
    let sig = signature.trim();
    let Some(lparen) = sig.find('(') else {
        return false;
    };
    let mut depth = 0i32;
    let mut rparen = None;
    for (i, ch) in sig[lparen..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    rparen = Some(lparen + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(rparen) = rparen else {
        return false;
    };
    let inner = &sig[lparen + 1..rparen];
    // split top-level commas
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    depth = 0;
    for ch in inner.chars() {
        match ch {
            '(' | '[' | '<' => {
                depth += 1;
                cur.push(ch);
            }
            ')' | ']' | '>' => {
                depth -= 1;
                cur.push(ch);
            }
            ',' if depth == 0 => {
                parts.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    if !cur.trim().is_empty() {
        parts.push(cur.trim().to_string());
    }
    let Some(param) = parts.get(index) else {
        return false;
    };
    // param may be "value name" or just "value"
    let ty = param.split_whitespace().next().unwrap_or("");
    ty == "value" || ty == "any"
}
fn call_ffi(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 3 || as_str(&args[1]).is_none() || as_list(&args[2]).is_none() {
        return Err(fail(
            "ffiCall(address, signature, arguments) expects an address, signature, and list",
            line,
            column,
        ));
    }
    let address = address(&args[0], "ffiCall", line, column).map_err(|_| {
        fail(
            "ffiCall() expects a non-zero function address",
            line,
            column,
        )
    })?;
    let values = as_list(&args[2]).unwrap();
    let owner = SYMBOLS.with(|symbols| symbols.borrow().get(&address).copied());
    if let Some(owner) = owner {
        let open = LIBRARIES.with(|libraries| libraries.borrow().contains_key(&owner));
        if !open {
            return Err(fail(
                "ffiCall() function address belongs to a closed library",
                line,
                column,
            ));
        }
    }
    call_native(address, as_str(&args[1]).unwrap(), values, line, column)
}

fn function_address(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let Some(address) = args.first().and_then(int_value) else {
        return Err(fail(
            "functionAddress(address) expects an integer address",
            line,
            column,
        ));
    };
    if address <= 0 {
        return Err(fail(
            "functionAddress() address must be non-zero",
            line,
            column,
        ));
    }
    Ok(Value::Int(address))
}

fn int_value(value: &Value) -> Option<i64> {
    match value {
        Value::Int(number) => Some(*number),
        Value::UInt64(number) if *number <= i64::MAX as u64 => Some(*number as i64),
        _ => None,
    }
}

fn native_call(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    const USAGE: &str =
        "nativeCall(address, signature, arguments) expects an address, a signature string and a list of arguments";
    if args.len() != 3 || int_value(&args[0]).is_none() || as_str(&args[1]).is_none() {
        return Err(fail(USAGE, line, column));
    }
    let address = int_value(&args[0]).unwrap();
    if address <= 0 {
        return Err(fail(
            "nativeCall() function address must be non-zero",
            line,
            column,
        ));
    }
    let list = match &args[2] {
        Value::None => Vec::new(),
        Value::List(items) => (**items).clone(),
        _ => return Err(fail("nativeCall() arguments must be a list", line, column)),
    };
    let signature = as_str(&args[1]).unwrap();
    let signature = if signature.starts_with("cdecl:") {
        signature.to_string()
    } else {
        format!("cdecl:{signature}")
    };
    call_native(address as usize, &signature, &list, line, column)
}

/// Dispatch an FFI builtin, returning `None` for other names.
pub fn call(
    name: &str,
    args: &[Value],
    line: i32,
    column: i32,
) -> Result<Option<Value>, Diagnostic> {
    let value = match name {
        "ffiLoadLibrary" => load_library(args, line, column)?,
        "ffiLookup" => lookup(args, line, column)?,
        "ffiCloseLibrary" => close_library(args, line, column)?,
        "ffiCallback" => make_callback(args, line, column)?,
        "ffiFreeCallback" => free_callback(args, line, column)?,
        "ffiCall" => call_ffi(args, line, column)?,
        "functionAddress" | "nativeFunctionAddress" => function_address(args, line, column)?,
        "nativeCall" => native_call(args, line, column)?,
        _ => return Ok(None),
    };
    Ok(Some(value))
}

// --- Dynamic library loading (POSIX dlopen / Windows LoadLibrary) ----------

#[cfg(unix)]
mod dynlib {
    use super::*;

    pub(crate) unsafe fn load_dynamic_library(path: &CString) -> *mut c_void {
        libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL)
    }

    pub(crate) unsafe fn lookup_symbol(library: *mut c_void, symbol: *const c_char) -> *mut c_void {
        libc::dlsym(library, symbol)
    }

    pub(crate) unsafe fn unload_dynamic_library(handle: *mut c_void) {
        let _ = libc::dlclose(handle);
    }

    pub(crate) fn last_dynamic_library_error() -> String {
        unsafe {
            let error = libc::dlerror();
            if error.is_null() {
                String::new()
            } else {
                CStr::from_ptr(error).to_string_lossy().into_owned()
            }
        }
    }
}

#[cfg(windows)]
mod dynlib {
    use super::*;
    use libloading::Library;

    pub(crate) unsafe fn load_dynamic_library(path: &CString) -> *mut c_void {
        match Library::new(path.to_string_lossy().as_ref()) {
            Ok(library) => Box::into_raw(Box::new(library)) as *mut c_void,
            Err(_) => std::ptr::null_mut(),
        }
    }

    pub(crate) unsafe fn lookup_symbol(library: *mut c_void, symbol: *const c_char) -> *mut c_void {
        let library = &*(library as *mut Library);
        unsafe {
            let name = CStr::from_ptr(symbol).to_bytes();
            match library.get::<*mut c_void>(name) {
                Ok(symbol_ptr) => *symbol_ptr,
                Err(_) => std::ptr::null_mut(),
            }
        }
    }

    pub(crate) unsafe fn unload_dynamic_library(handle: *mut c_void) {
        let library = Box::from_raw(handle as *mut Library);
        drop(library);
    }

    pub(crate) fn last_dynamic_library_error() -> String {
        String::new()
    }
}
