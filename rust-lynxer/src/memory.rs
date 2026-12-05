use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use crate::builtins::{parse_memory_struct_layout, MemoryStructLayout};
use crate::error::Diagnostic;
use crate::value::Value;

// Vec-backed regions are eagerly initialized, so bound script-controlled allocations.
const MAX_ALLOCATION_SIZE: usize = 256 * 1024 * 1024;
const FIRST_ADDRESS: i64 = 0x1_0000;
const ADDRESS_STRIDE: i64 = 0x1_000;

struct MemoryState {
    next_address: i64,
    live: HashMap<i64, Vec<u8>>,
    freed: HashSet<i64>,
    blocks: HashMap<i64, BlockInfo>,
    structs: HashMap<i64, MemoryStructLayout>,
}

#[derive(Clone)]
struct BlockInfo {
    type_name: String,
    count: usize,
}

impl Default for MemoryState {
    fn default() -> Self {
        Self {
            next_address: FIRST_ADDRESS,
            live: HashMap::new(),
            freed: HashSet::new(),
            blocks: HashMap::new(),
            structs: HashMap::new(),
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
    let bytes = allocate_bytes(size, who, line, column)?;
    let address = state.next_address;
    state.next_address = state
        .next_address
        .checked_add(ADDRESS_STRIDE)
        .ok_or_else(|| fail(format!("{who} failed: out of memory"), line, column))?;
    state.live.insert(address, bytes);
    state.freed.remove(&address);
    Ok(address)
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
    let bytes = state
        .live
        .get(&address)
        .ok_or_else(|| fail("invalid native memory address", line, column))?;
    let start = offset as usize;
    if start > bytes.len() || size > bytes.len() - start {
        return Err(fail("memory access is out of bounds", line, column));
    }
    Ok((start, start + size))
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
    let contents = if address != 0 {
        let Some(old) = memory.live.get(&address) else {
            return Err(if memory.freed.contains(&address) {
                fail("address refers to freed memory", line, column)
            } else {
                fail("invalid native memory address", line, column)
            });
        };
        old.clone()
    } else {
        Vec::new()
    };
    if size == 0 {
        if address != 0 {
            memory.live.remove(&address);
            memory.freed.insert(address);
        }
        return Ok(Value::Int(0));
    }
    let mut resized = allocate_bytes(size as usize, "memoryReallocate()", line, column)?;
    let count = contents.len().min(resized.len());
    resized[..count].copy_from_slice(&contents[..count]);
    let new_address = memory.next_address;
    memory.next_address = memory
        .next_address
        .checked_add(ADDRESS_STRIDE)
        .ok_or_else(|| fail("memoryReallocate() failed: out of memory", line, column))?;
    memory.live.insert(new_address, resized);
    memory.freed.remove(&new_address);
    memory.blocks.remove(&new_address);
    memory.structs.remove(&new_address);
    if address != 0 {
        memory.live.remove(&address);
        memory.freed.insert(address);
        memory.blocks.remove(&address);
        memory.structs.remove(&address);
    }
    Ok(Value::Int(new_address))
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
    memory.freed.insert(address);
    memory.blocks.remove(&address);
    memory.structs.remove(&address);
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
    let bytes = memory
        .live
        .get_mut(&address)
        .expect("validated allocation must remain registered");
    bytes[start..end].fill(value as u8);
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
    let (source_start, source_end) = allocation_range(
        &memory,
        source,
        0,
        size as usize,
        "memoryCopy()",
        line,
        column,
    )?;
    let contents = memory
        .live
        .get(&source)
        .expect("validated source allocation must remain registered")[source_start..source_end]
        .to_vec();
    memory
        .live
        .get_mut(&destination)
        .expect("validated destination allocation must remain registered")
        [destination_start..destination_end]
        .copy_from_slice(&contents);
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
    Ok(read_value(
        &memory
            .live
            .get(&address)
            .expect("validated allocation must remain registered")[start..end],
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
    memory
        .live
        .get_mut(&address)
        .expect("validated allocation must remain registered")[start..end]
        .copy_from_slice(&bytes);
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
    let mut bytes = memory
        .live
        .get(&address)
        .expect("validated allocation must remain registered")[start..end]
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
    memory
        .live
        .get_mut(&address)
        .expect("validated allocation must remain registered")[start..end]
        .copy_from_slice(&bytes);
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
