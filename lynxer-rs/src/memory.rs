use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use crate::builtins::{parse_memory_struct_layout, MemoryStructLayout};
use crate::error::Diagnostic;
use crate::value::Value;

// Vec-backed regions are eagerly initialized, so bound script-controlled allocations.
const MAX_ALLOCATION_SIZE: usize = 256 * 1024 * 1024;

struct Allocation {
    size: usize,
    bytes: Vec<u8>,
}

struct MemoryState {
    next_handle: i64,
    live: HashMap<i64, Allocation>, // real pointer address -> allocation
    freed: HashSet<i64>,
    blocks: HashMap<i64, BlockInfo>,
    structs: HashMap<i64, MemoryStructLayout>,
    handles: HashMap<i64, NativeHandle>,
    protections: HashMap<i64, Vec<ProtectedRange>>,
}

#[derive(Clone)]
struct BlockInfo {
    type_name: String,
    count: usize,
}

struct NativeHandle {
    address: i64,
    alive: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MemoryProtection {
    Read,
    ReadWrite,
    Execute,
    None,
}

#[derive(Clone, Copy)]
enum MemoryAccess {
    Read,
    Write,
    ReadWrite,
}

#[derive(Clone, Copy)]
struct ProtectedRange {
    start: usize,
    end: usize,
    protection: MemoryProtection,
}

impl Default for MemoryState {
    fn default() -> Self {
        Self {
            next_handle: 1,
            live: HashMap::new(),
            freed: HashSet::new(),
            blocks: HashMap::new(),
            structs: HashMap::new(),
            handles: HashMap::new(),
            protections: HashMap::new(),
        }
    }
}

fn state() -> &'static Mutex<MemoryState> {
    static MEMORY: OnceLock<Mutex<MemoryState>> = OnceLock::new();
    MEMORY.get_or_init(|| Mutex::new(MemoryState::default()))
}

fn fail(message: impl Into<String>, line: i32, column: i32) -> Diagnostic {
    Diagnostic::new(message, line, column)
}

fn integer(value: &Value) -> Option<i64> {
    match value {
        Value::Int(value) => Some(*value),
        Value::UInt64(value) => Some(*value as i64),
        _ => None,
    }
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Int(value) => Some(*value as f64),
        Value::UInt64(value) => Some(*value as f64),
        Value::Float(value) => Some(*value),
        _ => None,
    }
}

fn allocation_arg(
    args: &[Value],
    index: usize,
    who: &str,
    line: i32,
    column: i32,
) -> Result<i64, Diagnostic> {
    args.get(index)
        .and_then(integer)
        .ok_or_else(|| fail(format!("{who} expects integer arguments"), line, column))
}

fn new_allocation(
    state: &mut MemoryState,
    size: usize,
    who: &str,
    line: i32,
    column: i32,
) -> Result<i64, Diagnostic> {
    if size > MAX_ALLOCATION_SIZE {
        return Err(fail(format!("{who} failed: out of memory"), line, column));
    }
    let bytes = allocate_bytes(size, who, line, column)?;
    let ptr = unsafe { libc::malloc(if size == 0 { 1 } else { size }) } as usize as i64;
    if ptr == 0 {
        return Err(fail(format!("{who} failed: out of memory"), line, column));
    }
    if size > 0 {
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, size);
        }
    }
    state.live.insert(ptr, Allocation { size, bytes });
    state.freed.remove(&ptr);
    Ok(ptr)
}

fn allocate_bytes(size: usize, who: &str, line: i32, column: i32) -> Result<Vec<u8>, Diagnostic> {
    if size > MAX_ALLOCATION_SIZE {
        return Err(fail(format!("{who} failed: out of memory"), line, column));
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size)
        .map_err(|_| fail(format!("{who} failed: out of memory"), line, column))?;
    bytes.resize(size, 0);
    Ok(bytes)
}

fn allocation_range(
    state: &MemoryState,
    address: i64,
    offset: i64,
    size: usize,
    who: &str,
    line: i32,
    column: i32,
) -> Result<(usize, usize), Diagnostic> {
    if address < 0 {
        return Err(fail(
            format!("{who} address cannot be negative"),
            line,
            column,
        ));
    }
    if offset < 0 {
        return Err(fail(
            format!("{who} offset cannot be negative"),
            line,
            column,
        ));
    }
    if state.freed.contains(&address) {
        return Err(fail("address refers to freed memory", line, column));
    }
    let alloc = state
        .live
        .get(&address)
        .ok_or_else(|| fail("invalid native memory address", line, column))?;
    let start = offset as usize;
    if start > alloc.size || size > alloc.size - start {
        return Err(fail("memory access is out of bounds", line, column));
    }
    Ok((start, start + size))
}

fn write_allocation_bytes(memory: &mut MemoryState, address: i64, start: usize, data: &[u8]) {
    let alloc = memory
        .live
        .get_mut(&address)
        .expect("validated allocation must remain registered");
    let end = start + data.len();
    alloc.bytes[start..end].copy_from_slice(data);
    unsafe {
        std::ptr::copy_nonoverlapping(
            data.as_ptr(),
            (address as usize as *mut u8).add(start),
            data.len(),
        );
    }
}

fn check_access(
    state: &MemoryState,
    address: i64,
    start: usize,
    end: usize,
    access: MemoryAccess,
    line: i32,
    column: i32,
) -> Result<(), Diagnostic> {
    let Some(ranges) = state.protections.get(&address) else {
        return Ok(());
    };
    let (read, write) = match access {
        MemoryAccess::Read => (true, false),
        MemoryAccess::Write => (false, true),
        MemoryAccess::ReadWrite => (true, true),
    };
    for range in ranges
        .iter()
        .filter(|range| start < range.end && range.start < end)
    {
        let readable = matches!(
            range.protection,
            MemoryProtection::Read | MemoryProtection::ReadWrite | MemoryProtection::Execute
        );
        let writable = range.protection == MemoryProtection::ReadWrite;
        if (read && !readable) || (write && !writable) {
            return Err(fail(
                "memory access denied by memoryProtect()",
                line,
                column,
            ));
        }
    }
    Ok(())
}

fn update_protection(
    state: &mut MemoryState,
    address: i64,
    start: usize,
    end: usize,
    protection: MemoryProtection,
) {
    let mut ranges = Vec::new();
    for range in state.protections.remove(&address).unwrap_or_default() {
        if range.end <= start || range.start >= end {
            ranges.push(range);
        } else {
            if range.start < start {
                ranges.push(ProtectedRange {
                    end: start,
                    ..range
                });
            }
            if range.end > end {
                ranges.push(ProtectedRange {
                    start: end,
                    ..range
                });
            }
        }
    }
    if protection != MemoryProtection::ReadWrite {
        ranges.push(ProtectedRange {
            start,
            end,
            protection,
        });
    }
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<ProtectedRange> = Vec::with_capacity(ranges.len());
    for range in ranges {
        if let Some(previous) = merged.last_mut() {
            if previous.end == range.start && previous.protection == range.protection {
                previous.end = range.end;
                continue;
            }
        }
        merged.push(range);
    }
    if !merged.is_empty() {
        state.protections.insert(address, merged);
    }
}

fn allocate(args: &[Value], zeroed: bool, line: i32, column: i32) -> Result<Value, Diagnostic> {
    let (size, who) = if zeroed {
        let count = allocation_arg(args, 0, "memoryAllocateZeroed(count, size)", line, column)?;
        let size = allocation_arg(args, 1, "memoryAllocateZeroed(count, size)", line, column)?;
        if count < 0 || size < 0 {
            return Err(fail(
                "memoryAllocateZeroed() arguments cannot be negative",
                line,
                column,
            ));
        }
        let total = (count as usize)
            .checked_mul(size as usize)
            .ok_or_else(|| fail("memoryAllocateZeroed() failed: out of memory", line, column))?;
        (total, "memoryAllocateZeroed()")
    } else {
        let size = allocation_arg(args, 0, "memoryAllocate(size)", line, column)?;
        if size < 0 {
            return Err(fail(
                "memoryAllocate() size cannot be negative",
                line,
                column,
            ));
        }
        (size as usize, "memoryAllocate()")
    };
    let address = new_allocation(
        &mut state().lock().expect("memory registry mutex poisoned"),
        size,
        who,
        line,
        column,
    )?;
    Ok(Value::Int(address))
}

fn reallocate(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let address = allocation_arg(args, 0, "memoryReallocate(address, size)", line, column)?;
    let size = allocation_arg(args, 1, "memoryReallocate(address, size)", line, column)?;
    if address < 0 || size < 0 {
        return Err(fail(
            "memoryReallocate() arguments cannot be negative",
            line,
            column,
        ));
    }
    let mut memory = state().lock().expect("memory registry mutex poisoned");
    if size == 0 {
        if address != 0 {
            if memory.live.remove(&address).is_none() {
                return Err(if memory.freed.contains(&address) {
                    fail("address refers to freed memory", line, column)
                } else {
                    fail("invalid native memory address", line, column)
                });
            }
            unsafe {
                libc::free(address as usize as *mut libc::c_void);
            }
            memory.freed.insert(address);
            memory.blocks.remove(&address);
            memory.structs.remove(&address);
            memory.protections.remove(&address);
        }
        return Ok(Value::Int(0));
    }
    let size_usize = size as usize;
    if size_usize > MAX_ALLOCATION_SIZE {
        return Err(fail(
            "memoryReallocate() failed: out of memory",
            line,
            column,
        ));
    }
    let (old_bytes, old_size) = if address != 0 {
        let Some(old) = memory.live.get(&address) else {
            return Err(if memory.freed.contains(&address) {
                fail("address refers to freed memory", line, column)
            } else {
                fail("invalid native memory address", line, column)
            });
        };
        (old.bytes.clone(), old.size)
    } else {
        (Vec::new(), 0usize)
    };
    let new_ptr = unsafe {
        if address == 0 {
            libc::malloc(size_usize)
        } else {
            libc::realloc(address as usize as *mut libc::c_void, size_usize)
        }
    } as usize as i64;
    if new_ptr == 0 {
        return Err(fail(
            "memoryReallocate() failed: out of memory",
            line,
            column,
        ));
    }
    let mut resized = old_bytes;
    resized.resize(size_usize, 0);
    // sync bytes mirror with real memory (realloc preserved prefix)
    unsafe {
        std::ptr::copy_nonoverlapping(
            new_ptr as *const u8,
            resized.as_mut_ptr(),
            size_usize.min(old_size),
        );
    }
    if size_usize > old_size {
        // new area already zeroed? realloc doesn't zero; match malloc+copy behavior
        for b in resized.iter_mut().skip(old_size) {
            *b = 0;
        }
        unsafe {
            std::ptr::write_bytes(
                (new_ptr as usize as *mut u8).add(old_size),
                0,
                size_usize - old_size,
            );
        }
    }
    memory.live.insert(
        new_ptr,
        Allocation {
            size: size_usize,
            bytes: resized,
        },
    );
    memory.freed.remove(&new_ptr);
    if address != 0 && address != new_ptr {
        memory.live.remove(&address);
        memory.freed.insert(address);
        memory.blocks.remove(&address);
        memory.structs.remove(&address);
        memory.protections.remove(&address);
    } else if address != 0 {
        memory.blocks.remove(&address);
        memory.structs.remove(&address);
    }
    Ok(Value::Int(new_ptr))
}

fn free(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let address = allocation_arg(args, 0, "memoryFree(address)", line, column)?;
    if address < 0 {
        return Err(fail(
            "memoryFree() address cannot be negative",
            line,
            column,
        ));
    }
    let mut memory = state().lock().expect("memory registry mutex poisoned");
    if memory.live.remove(&address).is_none() {
        return Err(if memory.freed.contains(&address) {
            fail("address refers to freed memory", line, column)
        } else {
            fail("invalid native memory address", line, column)
        });
    }
    unsafe {
        libc::free(address as usize as *mut libc::c_void);
    }
    memory.freed.insert(address);
    memory.blocks.remove(&address);
    memory.structs.remove(&address);
    memory.protections.remove(&address);
    Ok(Value::None)
}

fn block_allocate(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || !matches!(args[0], Value::Str(_)) || integer(&args[1]).is_none() {
        return Err(fail(
            "memoryBlockAllocate(type, count) expects a type string and a count",
            line,
            column,
        ));
    }
    let Value::Str(type_name) = &args[0] else {
        unreachable!("argument type checked above")
    };
    let typed_kind = kind(type_name)
        .ok_or_else(|| fail(format!("unknown memory type '{type_name}'"), line, column))?;
    let count = integer(&args[1]).expect("argument type checked above");
    if count < 0 {
        return Err(fail(
            "memoryBlockAllocate() count cannot be negative",
            line,
            column,
        ));
    }
    let byte_count = (count as usize)
        .checked_mul(typed_kind.size)
        .ok_or_else(|| fail("memoryBlockAllocate() failed: out of memory", line, column))?;
    let mut memory = state().lock().expect("memory registry mutex poisoned");
    let address = new_allocation(
        &mut memory,
        byte_count,
        "memoryBlockAllocate()",
        line,
        column,
    )?;
    memory.blocks.insert(
        address,
        BlockInfo {
            type_name: type_name.clone(),
            count: count as usize,
        },
    );
    Ok(Value::Int(address))
}

fn block_view(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 3 || integer(&args[0]).is_none() || !matches!(args[1], Value::Str(_)) {
        return Err(fail(
            "memoryBlockView(address, type, count) expects an address, a type string, and a count",
            line,
            column,
        ));
    }
    let address = integer(&args[0]).expect("argument type checked above");
    let Value::Str(type_name) = &args[1] else {
        unreachable!("argument type checked above")
    };
    let typed_kind = kind(type_name)
        .ok_or_else(|| fail(format!("unknown memory type '{type_name}'"), line, column))?;
    let count = integer(&args[2]).ok_or_else(|| {
        fail(
            "memoryBlockView(address, type, count) expects an address, a type string, and a count",
            line,
            column,
        )
    })?;
    if address < 0 || count < 0 {
        return Err(fail(
            "memoryBlockView() address and count cannot be negative",
            line,
            column,
        ));
    }
    let byte_count = (count as usize)
        .checked_mul(typed_kind.size)
        .ok_or_else(|| fail("memory access is out of bounds", line, column))?;
    let mut memory = state().lock().expect("memory registry mutex poisoned");
    allocation_range(
        &memory,
        address,
        0,
        byte_count,
        "memoryBlockView()",
        line,
        column,
    )?;
    memory.blocks.insert(
        address,
        BlockInfo {
            type_name: type_name.clone(),
            count: count as usize,
        },
    );
    Ok(Value::Int(address))
}

fn get_block(address: i64, line: i32, column: i32) -> Result<BlockInfo, Diagnostic> {
    state()
        .lock()
        .expect("memory registry mutex poisoned")
        .blocks
        .get(&address)
        .cloned()
        .ok_or_else(|| {
            fail(
                "address is not a typed block; allocate it with memoryBlockAllocate()",
                line,
                column,
            )
        })
}

fn block_get(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || integer(&args[0]).is_none() || integer(&args[1]).is_none() {
        return Err(fail(
            "memoryBlockGet(address, index) expects an address and an index",
            line,
            column,
        ));
    }
    let address = integer(&args[0]).expect("argument type checked above");
    let index = integer(&args[1]).expect("argument type checked above");
    let block = get_block(address, line, column)?;
    if index < 0 || index as usize >= block.count {
        return Err(fail(
            "memoryBlockGet() index is out of bounds",
            line,
            column,
        ));
    }
    let offset = index * kind(&block.type_name).expect("registered type").size as i64;
    typed_read(
        &[args[0].clone(), Value::Int(offset)],
        &block.type_name,
        line,
        column,
    )
}

fn block_set(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 3 || integer(&args[0]).is_none() || integer(&args[1]).is_none() {
        return Err(fail(
            "memoryBlockSet(address, index, value) expects an address, an index and a value",
            line,
            column,
        ));
    }
    let address = integer(&args[0]).expect("argument type checked above");
    let index = integer(&args[1]).expect("argument type checked above");
    let block = get_block(address, line, column)?;
    if index < 0 || index as usize >= block.count {
        return Err(fail(
            "memoryBlockSet() index is out of bounds",
            line,
            column,
        ));
    }
    let offset = index * kind(&block.type_name).expect("registered type").size as i64;
    typed_write(
        &[args[0].clone(), Value::Int(offset), args[2].clone()],
        &block.type_name,
        line,
        column,
    )
}

fn block_length(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 || integer(&args[0]).is_none() {
        return Err(fail(
            "memoryBlockLength(address) expects an address",
            line,
            column,
        ));
    }
    let address = integer(&args[0]).expect("argument type checked above");
    Ok(Value::Int(get_block(address, line, column)?.count as i64))
}

fn struct_allocate(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let Some(Value::Str(layout_text)) = args.first() else {
        return Err(fail(
            "struct layout must be a comma-separated '<type> <name>' string",
            line,
            column,
        ));
    };
    let layout = parse_memory_struct_layout(layout_text, line, column)?;
    let mut memory = state().lock().expect("memory registry mutex poisoned");
    let address = new_allocation(
        &mut memory,
        layout.size,
        "nativeStructAllocate()",
        line,
        column,
    )?;
    memory.structs.insert(address, layout);
    Ok(Value::Int(address))
}

fn struct_layout(address: i64, line: i32, column: i32) -> Result<MemoryStructLayout, Diagnostic> {
    state()
        .lock()
        .expect("memory registry mutex poisoned")
        .structs
        .get(&address)
        .cloned()
        .ok_or_else(|| {
            fail(
                "address is not a native struct; allocate it with nativeStructAllocate()",
                line,
                column,
            )
        })
}

fn struct_get(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || integer(&args[0]).is_none() || !matches!(args[1], Value::Str(_)) {
        return Err(fail(
            "nativeStructGet(address, field) expects an address and a field name",
            line,
            column,
        ));
    }
    let address = integer(&args[0]).expect("argument type checked above");
    let Value::Str(field_name) = &args[1] else {
        unreachable!("argument type checked above")
    };
    let layout = struct_layout(address, line, column)?;
    let field = layout
        .fields
        .iter()
        .find(|field| field.name == *field_name)
        .ok_or_else(|| fail(format!("struct has no field '{field_name}'"), line, column))?;
    typed_read(
        &[args[0].clone(), Value::Int(field.offset as i64)],
        &field.type_name,
        line,
        column,
    )
}

fn struct_set(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 3 || integer(&args[0]).is_none() || !matches!(args[1], Value::Str(_)) {
        return Err(fail(
            "nativeStructSet(address, field, value) expects an address, a field name and a value",
            line,
            column,
        ));
    }
    let address = integer(&args[0]).expect("argument type checked above");
    let Value::Str(field_name) = &args[1] else {
        unreachable!("argument type checked above")
    };
    let layout = struct_layout(address, line, column)?;
    let field = layout
        .fields
        .iter()
        .find(|field| field.name == *field_name)
        .ok_or_else(|| fail(format!("struct has no field '{field_name}'"), line, column))?;
    typed_write(
        &[
            args[0].clone(),
            Value::Int(field.offset as i64),
            args[2].clone(),
        ],
        &field.type_name,
        line,
        column,
    )
}

fn native_handle_allocate(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 || integer(&args[0]).is_none() {
        return Err(fail(
            "nativeHandleAllocate(size) expects a size",
            line,
            column,
        ));
    }
    let size = integer(&args[0]).expect("argument type checked above");
    if size < 0 {
        return Err(fail(
            "nativeHandleAllocate() size cannot be negative",
            line,
            column,
        ));
    }
    let mut memory = state().lock().expect("memory registry mutex poisoned");
    let address = new_allocation(
        &mut memory,
        size as usize,
        "nativeHandleAllocate()",
        line,
        column,
    )?;
    let handle = memory.next_handle;
    memory.next_handle = memory.next_handle.checked_add(1).ok_or_else(|| {
        fail(
            "nativeHandleAllocate() failed: out of handles",
            line,
            column,
        )
    })?;
    memory.handles.insert(
        handle,
        NativeHandle {
            address,
            alive: true,
        },
    );
    Ok(Value::Int(handle))
}

fn native_handle(args: &[Value], line: i32, column: i32) -> Result<NativeHandle, Diagnostic> {
    if args.len() != 1 || integer(&args[0]).is_none() {
        return Err(fail(
            "nativeHandle*(handle) expects an integer handle",
            line,
            column,
        ));
    }
    let handle = integer(&args[0]).expect("argument type checked above");
    state()
        .lock()
        .expect("memory registry mutex poisoned")
        .handles
        .get(&handle)
        .map(|handle| NativeHandle {
            address: handle.address,
            alive: handle.alive,
        })
        .ok_or_else(|| fail("unknown native handle", line, column))
}

fn native_handle_address(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    let handle = native_handle(args, line, column)?;
    if !handle.alive {
        return Err(fail("native handle has been freed", line, column));
    }
    Ok(Value::Int(handle.address))
}

fn native_handle_is_alive(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    Ok(Value::Bool(native_handle(args, line, column)?.alive))
}

fn native_handle_free(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 || integer(&args[0]).is_none() {
        return Err(fail(
            "nativeHandle*(handle) expects an integer handle",
            line,
            column,
        ));
    }
    let handle_id = integer(&args[0]).expect("argument type checked above");
    let mut memory = state().lock().expect("memory registry mutex poisoned");
    let handle = memory
        .handles
        .get(&handle_id)
        .ok_or_else(|| fail("unknown native handle", line, column))?;
    if handle.alive {
        let address = handle.address;
        if !memory.live.contains_key(&address) {
            return Err(if memory.freed.contains(&address) {
                fail("address refers to freed memory", line, column)
            } else {
                fail("invalid native memory address", line, column)
            });
        }
        memory.live.remove(&address);
        memory.freed.insert(address);
        memory.blocks.remove(&address);
        memory.structs.remove(&address);
        memory
            .handles
            .get_mut(&handle_id)
            .expect("validated handle must remain registered")
            .alive = false;
    }
    Ok(Value::None)
}

fn get_address(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 || integer(&args[0]).is_none() {
        return Err(fail(
            "getAddress(value) expects a native address",
            line,
            column,
        ));
    }
    let address = integer(&args[0]).expect("argument type checked above");
    if address <= 0 {
        return Err(fail(
            "getAddress() expects a non-zero native address",
            line,
            column,
        ));
    }
    if !state()
        .lock()
        .expect("memory registry mutex poisoned")
        .live
        .contains_key(&address)
    {
        return Err(fail(
            "getAddress() value is not a live native allocation",
            line,
            column,
        ));
    }
    Ok(Value::Int(address))
}

fn get_address_value(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 1 || integer(&args[0]).is_none() {
        return Err(fail(
            "getAddressValue(address) expects a native address",
            line,
            column,
        ));
    }
    typed_read(&[args[0].clone(), Value::Int(0)], "int64", line, column)
}

fn modify_address_value(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 2 || integer(&args[0]).is_none() || number(&args[1]).is_none() {
        return Err(fail(
            "modifyAddressValue(address, value) expects an address and an integer",
            line,
            column,
        ));
    }
    typed_write(
        &[args[0].clone(), Value::Int(0), args[1].clone()],
        "int64",
        line,
        column,
    )
}

fn atomic_type(type_name: &str, line: i32, column: i32) -> Result<TypedKind, Diagnostic> {
    if matches!(type_name, "int32" | "uint32" | "int64" | "uint64") {
        return Ok(kind(type_name).expect("atomic types are memory types"));
    }
    Err(fail(
        "atomic type must be int32, uint32, int64 or uint64",
        line,
        column,
    ))
}

fn atomic_load(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 3 || integer(&args[0]).is_none() || integer(&args[1]).is_none() {
        return Err(fail(
            "atomicLoad(address, offset, type) expects an address, an offset and a type string",
            line,
            column,
        ));
    }
    let Value::Str(type_name) = &args[2] else {
        return Err(fail(
            "atomicLoad(address, offset, type) expects an address, an offset and a type string",
            line,
            column,
        ));
    };
    atomic_type(type_name, line, column)?;
    typed_read(&[args[0].clone(), args[1].clone()], type_name, line, column)
}

fn atomic_store(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 4
        || integer(&args[0]).is_none()
        || integer(&args[1]).is_none()
        || number(&args[3]).is_none()
    {
        return Err(fail(
            "atomicStore(address, offset, type, value) expects an address, an offset, a type string and a value",
            line,
            column,
        ));
    }
    let Value::Str(type_name) = &args[2] else {
        return Err(fail(
            "atomicStore(address, offset, type, value) expects an address, an offset, a type string and a value",
            line,
            column,
        ));
    };
    atomic_type(type_name, line, column)?;
    typed_write(
        &[args[0].clone(), args[1].clone(), args[3].clone()],
        type_name,
        line,
        column,
    )
}

fn signed_payload(value: &Value) -> i64 {
    match value {
        Value::Int(value) => *value,
        Value::UInt64(value) => *value as i64,
        Value::Float(value) => *value as i64,
        _ => unreachable!("atomic operations validate numeric values"),
    }
}

fn unsigned_payload(value: &Value) -> u64 {
    match value {
        Value::UInt64(value) => *value,
        Value::Int(value) => *value as u64,
        Value::Float(value) => *value as u64,
        _ => unreachable!("atomic operations validate numeric values"),
    }
}

fn atomic_add(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 4
        || integer(&args[0]).is_none()
        || integer(&args[1]).is_none()
        || number(&args[3]).is_none()
    {
        return Err(fail(
            "atomicAdd(address, offset, type, value) expects an address, an offset, a type string and a value",
            line,
            column,
        ));
    }
    let Value::Str(type_name) = &args[2] else {
        return Err(fail(
            "atomicAdd(address, offset, type, value) expects an address, an offset, a type string and a value",
            line,
            column,
        ));
    };
    let typed_kind = atomic_type(type_name, line, column)?;
    let address = integer(&args[0]).expect("address validated");
    let offset = integer(&args[1]).expect("offset validated");
    let mut memory = state().lock().expect("memory registry mutex poisoned");
    let (start, end) = allocation_range(
        &memory,
        address,
        offset,
        typed_kind.size,
        "atomicAdd",
        line,
        column,
    )?;
    check_access(
        &memory,
        address,
        start,
        end,
        MemoryAccess::ReadWrite,
        line,
        column,
    )?;
    let current = read_value(
        unsafe {
            std::slice::from_raw_parts((address as usize as *const u8).add(start), end - start)
        },
        typed_kind,
    );
    let next = match type_name.as_str() {
        "int32" => Value::Int(
            (signed_payload(&current) as i32).wrapping_add(signed_payload(&args[3]) as i32) as i64,
        ),
        "uint32" => Value::Int(
            (unsigned_payload(&current) as u32).wrapping_add(unsigned_payload(&args[3]) as u32)
                as i64,
        ),
        "int64" => Value::Int(signed_payload(&current).wrapping_add(signed_payload(&args[3]))),
        "uint64" => {
            Value::UInt64(unsigned_payload(&current).wrapping_add(unsigned_payload(&args[3])))
        }
        _ => unreachable!("atomic_type validated the type"),
    };
    let bytes = integer_bytes(&next, typed_kind.size, typed_kind.is_signed);
    write_allocation_bytes(&mut memory, address, start, &bytes);
    Ok(current)
}

fn volatile_read(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 3 || integer(&args[0]).is_none() || integer(&args[1]).is_none() {
        return Err(fail(
            "volatileRead(address, offset, type) expects an address, an offset and a type string",
            line,
            column,
        ));
    }
    let Value::Str(type_name) = &args[2] else {
        return Err(fail(
            "volatileRead(address, offset, type) expects an address, an offset and a type string",
            line,
            column,
        ));
    };
    if kind(type_name).is_none() {
        return Err(fail(
            format!("unknown memory type '{type_name}'"),
            line,
            column,
        ));
    }
    typed_read(&[args[0].clone(), args[1].clone()], type_name, line, column)
}

fn volatile_write(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 4
        || integer(&args[0]).is_none()
        || integer(&args[1]).is_none()
        || number(&args[3]).is_none()
    {
        return Err(fail(
            "volatileWrite(address, offset, type, value) expects an address, an offset, a type string and a value",
            line,
            column,
        ));
    }
    let Value::Str(type_name) = &args[2] else {
        return Err(fail(
            "volatileWrite(address, offset, type, value) expects an address, an offset, a type string and a value",
            line,
            column,
        ));
    };
    if kind(type_name).is_none() {
        return Err(fail(
            format!("unknown memory type '{type_name}'"),
            line,
            column,
        ));
    }
    typed_write(
        &[args[0].clone(), args[1].clone(), args[3].clone()],
        type_name,
        line,
        column,
    )
}

fn memory_protect(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 3 || integer(&args[0]).is_none() || integer(&args[1]).is_none() {
        return Err(fail(
            "memoryProtect(address, size, mode) expects an address, a size and a mode string",
            line,
            column,
        ));
    }
    let Value::Str(mode) = &args[2] else {
        return Err(fail(
            "memoryProtect(address, size, mode) expects an address, a size and a mode string",
            line,
            column,
        ));
    };
    let address = integer(&args[0]).expect("address validated");
    let size = integer(&args[1]).expect("size validated");
    if address < 0 || size <= 0 {
        return Err(fail(
            "memoryProtect() expects a non-negative address and a positive size",
            line,
            column,
        ));
    }
    #[cfg(windows)]
    {
        let _ = mode;
        return Err(fail(
            "memoryProtect() is only supported on POSIX hosts",
            line,
            column,
        ));
    }
    #[cfg(not(windows))]
    {
        let protection = match mode.as_str() {
            "read" => MemoryProtection::Read,
            "readwrite" => MemoryProtection::ReadWrite,
            "execute" => MemoryProtection::Execute,
            "none" => MemoryProtection::None,
            _ => {
                return Err(fail(
                    "memoryProtect() mode must be 'read', 'readwrite', 'execute' or 'none'",
                    line,
                    column,
                ));
            }
        };
        let mut memory = state().lock().expect("memory registry mutex poisoned");
        let (start, end) = allocation_range(
            &memory,
            address,
            0,
            size as usize,
            "memoryProtect()",
            line,
            column,
        )?;
        update_protection(&mut memory, address, start, end, protection);
        Ok(Value::None)
    }
}

fn set(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 3 {
        return Err(fail(
            "memorySet(address, value, size) expects three integer arguments",
            line,
            column,
        ));
    }
    let value = allocation_arg(args, 1, "memorySet(address, value, size)", line, column)?;
    let size = allocation_arg(args, 2, "memorySet(address, value, size)", line, column)?;
    if size < 0 {
        return Err(fail("memorySet() size cannot be negative", line, column));
    }
    let address = integer(&args[0])
        .ok_or_else(|| fail("memorySet() expects integer arguments", line, column))?;
    let mut memory = state().lock().expect("memory registry mutex poisoned");
    let (start, end) = allocation_range(
        &memory,
        address,
        0,
        size as usize,
        "memorySet()",
        line,
        column,
    )?;
    check_access(
        &memory,
        address,
        start,
        end,
        MemoryAccess::Write,
        line,
        column,
    )?;
    {
        let alloc = memory
            .live
            .get_mut(&address)
            .expect("validated allocation must remain registered");
        alloc.bytes[start..end].fill(value as u8);
        unsafe {
            std::ptr::write_bytes(
                (address as usize as *mut u8).add(start),
                value as u8,
                end - start,
            );
        }
    }
    Ok(Value::None)
}

fn copy(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 3 {
        return Err(fail(
            "memoryCopy(destination, source, size) expects three integer arguments",
            line,
            column,
        ));
    }
    let size = allocation_arg(
        args,
        2,
        "memoryCopy(destination, source, size)",
        line,
        column,
    )?;
    if size < 0 {
        return Err(fail("memoryCopy() size cannot be negative", line, column));
    }
    let destination = integer(&args[0])
        .ok_or_else(|| fail("memoryCopy() expects integer arguments", line, column))?;
    let source = integer(&args[1])
        .ok_or_else(|| fail("memoryCopy() expects integer arguments", line, column))?;
    let mut memory = state().lock().expect("memory registry mutex poisoned");
    let (destination_start, destination_end) = allocation_range(
        &memory,
        destination,
        0,
        size as usize,
        "memoryCopy()",
        line,
        column,
    )?;
    check_access(
        &memory,
        destination,
        destination_start,
        destination_end,
        MemoryAccess::Write,
        line,
        column,
    )?;
    let (source_start, source_end) = allocation_range(
        &memory,
        source,
        0,
        size as usize,
        "memoryCopy()",
        line,
        column,
    )?;
    check_access(
        &memory,
        source,
        source_start,
        source_end,
        MemoryAccess::Read,
        line,
        column,
    )?;
    let contents = unsafe {
        std::slice::from_raw_parts(
            (source as usize as *const u8).add(source_start),
            source_end - source_start,
        )
    }
    .to_vec();
    {
        let alloc = memory
            .live
            .get_mut(&destination)
            .expect("validated destination allocation must remain registered");
        alloc.bytes[destination_start..destination_end].copy_from_slice(&contents);
    }
    unsafe {
        // use memmove semantics for overlap
        std::ptr::copy(
            (source as usize as *const u8).add(source_start),
            (destination as usize as *mut u8).add(destination_start),
            contents.len(),
        );
    }
    Ok(Value::None)
}

#[derive(Clone, Copy)]
struct TypedKind {
    size: usize,
    is_float: bool,
    is_signed: bool,
}

fn kind(type_name: &str) -> Option<TypedKind> {
    let (size, is_float) = crate::builtins::memory_type_info(type_name)?;
    let is_signed = matches!(
        type_name,
        "int8" | "int16" | "int32" | "int64" | "float32" | "float64"
    );
    Some(TypedKind {
        size,
        is_float,
        is_signed,
    })
}

fn integer_bytes(value: &Value, size: usize, signed: bool) -> Vec<u8> {
    if size == 8 {
        if signed {
            return match value {
                Value::Int(value) => value.to_ne_bytes().to_vec(),
                Value::UInt64(value) => (*value as i64).to_ne_bytes().to_vec(),
                Value::Float(value) => (*value as i64).to_ne_bytes().to_vec(),
                _ => unreachable!("typed writes validate numeric values"),
            };
        }
        return match value {
            Value::UInt64(value) => value.to_ne_bytes().to_vec(),
            Value::Int(value) => (*value as u64).to_ne_bytes().to_vec(),
            Value::Float(value) => (*value as u64).to_ne_bytes().to_vec(),
            _ => unreachable!("typed writes validate numeric values"),
        };
    }
    let payload = match value {
        Value::Int(value) => *value,
        Value::UInt64(value) => *value as i64,
        Value::Float(value) => *value as i64,
        _ => unreachable!("typed writes validate numeric values"),
    };
    match size {
        1 => (payload as u8).to_ne_bytes().to_vec(),
        2 => (payload as u16).to_ne_bytes().to_vec(),
        4 => (payload as u32).to_ne_bytes().to_vec(),
        _ => unreachable!("supported memory types have widths 1, 2, 4, or 8"),
    }
}

fn read_value(bytes: &[u8], kind: TypedKind) -> Value {
    if kind.is_float {
        if kind.size == 4 {
            Value::Float(f32::from_ne_bytes(bytes.try_into().expect("4-byte value")) as f64)
        } else {
            Value::Float(f64::from_ne_bytes(bytes.try_into().expect("8-byte value")))
        }
    } else if kind.is_signed {
        let value = match kind.size {
            1 => i8::from_ne_bytes(bytes.try_into().expect("1-byte value")) as i64,
            2 => i16::from_ne_bytes(bytes.try_into().expect("2-byte value")) as i64,
            4 => i32::from_ne_bytes(bytes.try_into().expect("4-byte value")) as i64,
            _ => i64::from_ne_bytes(bytes.try_into().expect("8-byte value")),
        };
        Value::Int(value)
    } else {
        let value = match kind.size {
            1 => u8::from_ne_bytes(bytes.try_into().expect("1-byte value")) as u64,
            2 => u16::from_ne_bytes(bytes.try_into().expect("2-byte value")) as u64,
            4 => u32::from_ne_bytes(bytes.try_into().expect("4-byte value")) as u64,
            _ => return Value::UInt64(u64::from_ne_bytes(bytes.try_into().expect("8-byte value"))),
        };
        Value::Int(value as i64)
    }
}

fn typed_read(
    args: &[Value],
    type_name: &str,
    line: i32,
    column: i32,
) -> Result<Value, Diagnostic> {
    let typed_kind = kind(type_name).expect("typed handler has a supported type");
    if args.len() != 2 {
        return Err(fail(
            format!("memoryRead{type_name}(address, offset) expects an address and an offset"),
            line,
            column,
        ));
    }
    let address = integer(&args[0])
        .ok_or_else(|| fail("memoryRead expects integer arguments", line, column))?;
    let offset = integer(&args[1])
        .ok_or_else(|| fail("memoryRead expects integer arguments", line, column))?;
    let memory = state().lock().expect("memory registry mutex poisoned");
    let (start, end) = allocation_range(
        &memory,
        address,
        offset,
        typed_kind.size,
        "memoryRead",
        line,
        column,
    )?;
    check_access(
        &memory,
        address,
        start,
        end,
        MemoryAccess::Read,
        line,
        column,
    )?;
    Ok(read_value(
        unsafe {
            std::slice::from_raw_parts((address as usize as *const u8).add(start), end - start)
        },
        typed_kind,
    ))
}

fn typed_write(
    args: &[Value],
    type_name: &str,
    line: i32,
    column: i32,
) -> Result<Value, Diagnostic> {
    let typed_kind = kind(type_name).expect("typed handler has a supported type");
    if args.len() != 3 || number(&args[2]).is_none() {
        return Err(fail(
            format!(
                "memoryWrite{type_name}(address, offset, value) expects an address, an offset, and a value"
            ),
            line,
            column,
        ));
    }
    let address = integer(&args[0])
        .ok_or_else(|| fail("memoryWrite expects integer arguments", line, column))?;
    let offset = integer(&args[1])
        .ok_or_else(|| fail("memoryWrite expects integer arguments", line, column))?;
    let mut bytes = if typed_kind.is_float {
        if typed_kind.size == 4 {
            (number(&args[2]).expect("validated numeric value") as f32)
                .to_ne_bytes()
                .to_vec()
        } else {
            number(&args[2])
                .expect("validated numeric value")
                .to_ne_bytes()
                .to_vec()
        }
    } else {
        integer_bytes(&args[2], typed_kind.size, typed_kind.is_signed)
    };
    let mut memory = state().lock().expect("memory registry mutex poisoned");
    let (start, end) = allocation_range(
        &memory,
        address,
        offset,
        typed_kind.size,
        "memoryWrite",
        line,
        column,
    )?;
    check_access(
        &memory,
        address,
        start,
        end,
        MemoryAccess::Write,
        line,
        column,
    )?;
    {
        let alloc = memory
            .live
            .get_mut(&address)
            .expect("validated allocation must remain registered");
        alloc.bytes[start..end].copy_from_slice(&bytes);
        unsafe {
            std::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                (address as usize as *mut u8).add(start),
                end - start,
            );
        }
    }
    bytes.clear();
    Ok(Value::None)
}

fn endian_read(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 4 {
        return Err(fail(
            "memoryReadEndian(address, offset, type, order) expects an address, an offset, a type, and a byte order",
            line,
            column,
        ));
    }
    let (Value::Str(type_name), Value::Str(order)) = (&args[2], &args[3]) else {
        return Err(fail(
            "memoryReadEndian(address, offset, type, order) expects an address, an offset, a type, and a byte order",
            line,
            column,
        ));
    };
    let typed_kind = kind(type_name)
        .ok_or_else(|| fail(format!("unknown memory type '{type_name}'"), line, column))?;
    let big_endian = byte_order(order, "memoryReadEndian()", line, column)?;
    let address = integer(&args[0])
        .ok_or_else(|| fail("memoryReadEndian() expects integer arguments", line, column))?;
    let offset = integer(&args[1])
        .ok_or_else(|| fail("memoryReadEndian() expects integer arguments", line, column))?;
    let memory = state().lock().expect("memory registry mutex poisoned");
    let (start, end) = allocation_range(
        &memory,
        address,
        offset,
        typed_kind.size,
        "memoryReadEndian()",
        line,
        column,
    )?;
    check_access(
        &memory,
        address,
        start,
        end,
        MemoryAccess::Read,
        line,
        column,
    )?;
    let mut bytes = unsafe {
        std::slice::from_raw_parts((address as usize as *const u8).add(start), end - start)
    }
    .to_vec();
    if big_endian {
        bytes.reverse();
    }
    Ok(read_value(&bytes, typed_kind))
}

fn endian_write(args: &[Value], line: i32, column: i32) -> Result<Value, Diagnostic> {
    if args.len() != 5 || number(&args[4]).is_none() {
        return Err(fail(
            "memoryWriteEndian(address, offset, type, order, value) expects an address, an offset, a type, a byte order, and a value",
            line,
            column,
        ));
    }
    let (Value::Str(type_name), Value::Str(order)) = (&args[2], &args[3]) else {
        return Err(fail(
            "memoryWriteEndian(address, offset, type, order, value) expects an address, an offset, a type, a byte order, and a value",
            line,
            column,
        ));
    };
    let typed_kind = kind(type_name)
        .ok_or_else(|| fail(format!("unknown memory type '{type_name}'"), line, column))?;
    let big_endian = byte_order(order, "memoryWriteEndian()", line, column)?;
    let address = integer(&args[0]).ok_or_else(|| {
        fail(
            "memoryWriteEndian() expects integer arguments",
            line,
            column,
        )
    })?;
    let offset = integer(&args[1]).ok_or_else(|| {
        fail(
            "memoryWriteEndian() expects integer arguments",
            line,
            column,
        )
    })?;
    let mut bytes = if typed_kind.is_float {
        if typed_kind.size == 4 {
            (number(&args[4]).expect("validated numeric value") as f32)
                .to_ne_bytes()
                .to_vec()
        } else {
            number(&args[4])
                .expect("validated numeric value")
                .to_ne_bytes()
                .to_vec()
        }
    } else {
        integer_bytes(&args[4], typed_kind.size, typed_kind.is_signed)
    };
    if big_endian {
        bytes.reverse();
    }
    let mut memory = state().lock().expect("memory registry mutex poisoned");
    let (start, end) = allocation_range(
        &memory,
        address,
        offset,
        typed_kind.size,
        "memoryWriteEndian()",
        line,
        column,
    )?;
    check_access(
        &memory,
        address,
        start,
        end,
        MemoryAccess::Write,
        line,
        column,
    )?;
    write_allocation_bytes(&mut memory, address, start, &bytes);
    Ok(Value::None)
}

fn byte_order(order: &str, who: &str, line: i32, column: i32) -> Result<bool, Diagnostic> {
    match order {
        "big" | "be" => Ok(true),
        "little" | "le" => Ok(false),
        _ => Err(fail(
            format!("{who} order must be 'little', 'le', 'big', or 'be'"),
            line,
            column,
        )),
    }
}

pub fn call(
    name: &str,
    args: &[Value],
    line: i32,
    column: i32,
) -> Result<Option<Value>, Diagnostic> {
    let value = match name {
        "memoryAllocate" => allocate(args, false, line, column)?,
        "memoryAllocateZeroed" => allocate(args, true, line, column)?,
        "memoryReallocate" => reallocate(args, line, column)?,
        "memoryFree" => free(args, line, column)?,
        "memorySet" => set(args, line, column)?,
        "memoryCopy" => copy(args, line, column)?,
        "memoryBlockAllocate" | "memoryArrayAllocate" => block_allocate(args, line, column)?,
        "memoryBlockView" | "memoryArrayView" => block_view(args, line, column)?,
        "memoryBlockGet" | "memoryArrayGet" | "memoryViewGet" => block_get(args, line, column)?,
        "memoryBlockSet" | "memoryArraySet" | "memoryViewSet" => block_set(args, line, column)?,
        "memoryBlockLength" | "memoryArrayLength" | "memoryViewLength" => {
            block_length(args, line, column)?
        }
        "memoryStructAllocate" | "nativeStructAllocate" => struct_allocate(args, line, column)?,
        "memoryStructGet" | "nativeStructGet" => struct_get(args, line, column)?,
        "memoryStructSet" | "nativeStructSet" => struct_set(args, line, column)?,
        "nativeHandleAllocate" => native_handle_allocate(args, line, column)?,
        "nativeHandleAddress" => native_handle_address(args, line, column)?,
        "nativeHandleIsAlive" => native_handle_is_alive(args, line, column)?,
        "nativeHandleFree" => native_handle_free(args, line, column)?,
        "getAddress" => get_address(args, line, column)?,
        "getAddressValue" => get_address_value(args, line, column)?,
        "modifyAddressValue" => modify_address_value(args, line, column)?,
        "atomicLoad" => atomic_load(args, line, column)?,
        "atomicStore" => atomic_store(args, line, column)?,
        "atomicAdd" => atomic_add(args, line, column)?,
        "volatileRead" => volatile_read(args, line, column)?,
        "volatileWrite" => volatile_write(args, line, column)?,
        "memoryProtect" => memory_protect(args, line, column)?,
        "memoryReadEndian" => endian_read(args, line, column)?,
        "memoryWriteEndian" => endian_write(args, line, column)?,
        _ => {
            if let Some((type_name, is_write)) = typed_name(name) {
                if is_write {
                    typed_write(args, type_name, line, column)?
                } else {
                    typed_read(args, type_name, line, column)?
                }
            } else {
                return Ok(None);
            }
        }
    };
    Ok(Some(value))
}

fn typed_name(name: &str) -> Option<(&'static str, bool)> {
    let is_write = name.starts_with("memoryWrite");
    let type_name = name
        .strip_prefix("memoryRead")
        .or_else(|| name.strip_prefix("memoryWrite"))?;
    let type_name = match type_name {
        "Byte" => "byte",
        "Int8" => "int8",
        "UInt8" => "uint8",
        "Int16" => "int16",
        "UInt16" => "uint16",
        "Int32" => "int32",
        "UInt32" => "uint32",
        "Int64" => "int64",
        "UInt64" => "uint64",
        "Float32" => "float32",
        "Float64" => "float64",
        _ => return None,
    };
    Some((type_name, is_write))
}
