# Native compiler (`--compile`)

Status: **in progress (Job 1 / M1 foundation)**. This replaces the current
bundle-the-interpreter path with direct native machine-code (`--compile`; legacy bundler is `--compile-legacy`)
generation.

## Pipeline

```
source
  -> lexer/parser (existing front end, `lexer.cpp`/`parser.cpp`)
  -> AST (existing `ast.hpp`)
  -> semantic validation (compiler pass; reuses language rules, no interpreter execution)
  -> Lynxer IR (architecture-independent, SSA-ish/simple three-address blocks)
  -> IR optimizations (const fold, dead code, block simplify)
  -> target lowering (x86-64 or AArch64)
  -> machine code + data layout
  -> ELF64 executable writer
```

The interpreter (`runtime.cpp`) remains the reference executor. The native
compiler consumes AST and emits executables; it does not embed the interpreter.

## IR

Defined in `lynxer/compiler_ir.hpp`.

- **Module**: functions + string/data table + entry symbol.
- **Function**: name, params, return type, basic blocks.
- **Basic block**: label, ordered instructions, terminator.
- **Values**: virtual registers (`%rN`) plus typed immediates.
- **Types (initial)**: `i64`, `f64`, `bool`, `ptr` (opaque runtime object),
  `void`. Higher-level Lynxer values lower to runtime calls/boxed values.

Initial instructions (M1 subset):
- `const_i64`, `const_f64`, `const_bool`, `const_str` (string table id)
- `add/sub/mul/div/mod/neg` (typed)
- `cmp_*` producing `bool`
- `call` (direct symbol / builtin id), `ret`
- `br`, `cbr`
- `load_local`, `store_local` (lowered before regalloc or kept as stack slots)

The IR is dumpable (`--emit-ir` / debug dump) for testing.

## Value representation (native)

Native code uses two layers:

- **Unboxed fast path** for known primitive locals/temps: `i64` for `int/bool/bit/byte/numBool`-range values as appropriate, `f64` for `float`, pointers for strings/objects.
- **Boxed Lynxer value** for dynamic/`any`/unknown cases: a tagged value struct
  compatible with the Lynxer runtime ABI (`tag + payload`). Runtime helpers
  (`lynx_rt_*`) allocate, box/unbox, perform dynamic operations, and raise
  errors.

M1 uses unboxed integers/bools and runtime calls for strings/print.

## Runtime errors

Compiled code never silently ignores runtime failures. Operations that can fail
(type mismatch, divide/mod by zero, invalid cast, out-of-bounds, bad call)
lower to checks that call `lynx_rt_error(code, message, file, line, col)`.
`lynx_rt_error` prints a Lynxer-formatted diagnostic and exits with non-zero
status (same message/code contract as the interpreter).

## Backend separation

- Front end / AST / optimizer: existing shared code.
- `compiler_*` files: IR, lowering, semantic checks, pipeline.
- `codegen_x86_64.*`, `codegen_aarch64.*`: instruction encoding + frame/call lowering.
- `elf_writer.*`: ELF64 object/executable emission.
- `runtime_native/` (or linked runtime lib): small C ABI runtime for builtins,
  strings, memory, errors; compiled executables may link/static-include this.

The existing bundling compiler (`makeBundlePayload`/`writeBundledExecutable`)
remains only until the native path reaches feature parity for supported
targets, then is removed (phase 9).


## Native libraries (.so) / C ABI

Native libraries (`.so`/`.dll`) interact with compiled Lynxer programs the same
way they do with C:

- Calls use the platform C ABI (SysV AMD64 on Linux x86-64, AAPCS64 on Linux
  AArch64, Microsoft x64 on Windows x64).
- Lynxer FFI type signatures map to C types the same as the interpreter
  (`int/i64` -> int64_t, `float` -> double, `str` -> C string pointer/len by
  ABI, pointers/handles as pointer-sized integers).
- Dynamic modules are loaded/resolved by symbol name (dlopen/dlsym on Linux,
  LoadLibrary/GetProcAddress on Windows) with C symbol names; no C++ name
  mangling.
- A compiled program passes/receives values using the same C-compatible layout as
  a C caller would. This keeps Lynxer native modules interchangeable with C.

M5 runtime foundation in emitted binaries: `__lynx_panic` (stderr + exit 1) and
`__lynx_alloc` (mmap/VirtualAlloc-backed allocation) helpers are emitted in the
native x86-64 Linux codegen (C++/Rust) as the base for string/array/runtime
error handling.


## Supported subset (M1, current)

- Literals: int, bool, string (as data/print)
- Vars/assignment, arithmetic (`+ - * / %`), comparisons (`is/isnt/< <= > >=`)
- Control flow: `if/elif/else`, `while`, `do-while`, `for`, `range for (a .. b)`, `forever()`, `iterate(n)`, `break/continue`
- Functions, return values, calls, `print`/`println`
- Linux x86-64 native low-level memory builtins: `memoryAllocate/AllocateZeroed/Free/Reallocate`, `memoryRead/Write` (Int8/16/32/64 + UInt), `memoryCopy`, `memorySet`, `memoryTypeSize/Alignment/sizeOf` (string-literal fold)

Not yet in native subset (diagnosed): imports/modules, floats, string runtime ops, `not`/logical lowering beyond current forms, lists/tuples/indexing, try/catch, OOP/field/method forms, full builtin/runtime parity.

## Architecture support

- `x86_64` / `linux-x64`: ELF64, Linux syscalls, native runtime stubs (incl. memory). ✅
- `aarch64` / `linux-aarch64`: ELF64, Linux AArch64 syscalls. ✅ (M1 subset)
- `windows-x64`: PE64, KERNEL32 import (WriteFile/ExitProcess). ✅ (M1 subset)
- `windows-arm64`: PE64 ARM64, KERNEL32 import. ✅ emit/compile (run smoke limited by unwind metadata).

CLI: `--compile` (aliases: `--compile-native`, `--compile-new`), `--arch/--target`, `-o`, `--verbose`, `--emit-ir`. Legacy bundler: `--compile-legacy`.


## Benchmark (micro, local)

`while` sum loop (1,000,000 iterations), same program/result:

| Mode | real time |
|---|---:|
| Interpreter (`lynxer`) | ~1.95s |
| Native (`--compile-new`, x86-64 ELF) | ~0.01s |

(Indicative only; M1 subset, local Linux x86-64 host.)
